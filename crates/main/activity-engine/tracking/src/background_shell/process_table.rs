//! Asks the operating system for its processes, with another program: `PowerShell` on Windows, `ps` elsewhere.
//!
//! Starting `PowerShell` takes up to a second, so one stays open and answers each question. A question that
//! fails gives an empty list, and the next one starts a new program.

use std::io;
use std::process::Stdio;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::watch;
use tokio::time::timeout;
use uuid::Uuid;

use super::process_tree::{ProcessInfo, parse_posix_ps, parse_windows_csv};

/// How long one question may take.
const PROBE_TIMEOUT: Duration = Duration::from_millis(1500);

/// The `PowerShell` programs to try, in order.
const POWERSHELLS: [&str; 2] = ["pwsh.exe", "powershell.exe"];

/// The Windows errors after which the next program is not tried: too many open files, administrator rights
/// needed, and a file the system cannot access. Node reports these as an event, and the original goes on
/// only after a missing program there. It goes on after every error Node throws, such as access denied.
const FINAL_START_ERRORS: [i32; 3] = [4, 740, 1920];

/// Starts a program with its input and output connected, and its errors dropped.
pub trait ProgramStarter {
    type Program: RunningProgram;

    /// # Errors
    /// When the program does not start.
    fn start(&self, program: &str, arguments: &[&str]) -> io::Result<Self::Program>;
}

/// A program that was started. Dropping it ends it.
pub trait RunningProgram: Send {
    /// Writes to its input.
    fn write(&mut self, text: &str) -> impl Future<Output = io::Result<()>> + Send;

    /// The next piece of its output, or `None` at the end.
    fn read(&mut self) -> impl Future<Output = Option<Vec<u8>>> + Send;

    /// Whether it has ended by now.
    fn has_ended(&mut self) -> bool;

    /// Waits for its end, and says whether it ended well.
    fn succeeded(&mut self) -> impl Future<Output = bool> + Send;
}

/// The list of processes, from one `PowerShell` that stays open.
pub struct WindowsProcessTable<Starter: ProgramStarter> {
    starter: Starter,
    open: Mutex<OpenProgram<Starter::Program>>,
    disposed: watch::Sender<bool>,
}

/// The program that stays open.
enum OpenProgram<Program> {
    None,
    Waiting(PowerShellSession<Program>),
    /// The question that is under way holds it.
    Answering,
}

/// Says that the open program answers a question. When that ends with no program put back, there is none.
struct Answering<'table, Starter: ProgramStarter>(&'table WindowsProcessTable<Starter>);

impl<Starter: ProgramStarter> Answering<'_, Starter> {
    /// Keeps the program for the next question.
    fn put_back(self, session: PowerShellSession<Starter::Program>) {
        let mut open = self.0.open();
        if !*self.0.disposed.borrow() {
            *open = OpenProgram::Waiting(session);
        }
    }
}

impl<Starter: ProgramStarter> Drop for Answering<'_, Starter> {
    fn drop(&mut self) {
        let mut open = self.0.open();
        if matches!(*open, OpenProgram::Answering) {
            *open = OpenProgram::None;
        }
    }
}

struct PowerShellSession<Program> {
    program: Program,
    sentinel: String,
    output: String,
}

impl<Program: RunningProgram> PowerShellSession<Program> {
    /// Asks one question. `None` when the program ended or could not be written to.
    async fn ask(&mut self) -> Option<Vec<ProcessInfo>> {
        self.program.write("Q\n").await.ok()?;
        loop {
            // Each piece is decoded by itself, so a letter cut in two is damaged, as in the original.
            let piece = self.program.read().await?;
            self.output.push_str(&String::from_utf8_lossy(&piece));
            if let Some(end) = self.output.find(&self.sentinel) {
                let answer = parse_windows_csv(&self.output[..end]);
                self.output.drain(..end + self.sentinel.len());
                return Some(answer);
            }
        }
    }
}

impl<Starter: ProgramStarter> WindowsProcessTable<Starter> {
    pub fn new(starter: Starter) -> Self {
        Self {
            starter,
            open: Mutex::new(OpenProgram::None),
            disposed: watch::Sender::new(false),
        }
    }

    /// Every process, or an empty list when the question failed, when the open program still answers another
    /// one, and after [`Self::dispose`].
    pub async fn list_all(&self) -> Vec<ProcessInfo> {
        let mut disposed = self.disposed.subscribe();
        let answer = tokio::select! {
            biased;
            _ = disposed.wait_for(|disposed| *disposed) => None,
            answer = self.ask() => answer,
        };
        answer.unwrap_or_default()
    }

    fn open(&self) -> MutexGuard<'_, OpenProgram<Starter::Program>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn ask(&self) -> Option<Vec<ProcessInfo>> {
        match self.take_open() {
            OpenProgram::Answering => return None,
            OpenProgram::Waiting(mut session) => {
                let answering = Answering(self);
                let answer = timeout(PROBE_TIMEOUT, session.ask()).await.ok()??;
                answering.put_back(session);
                return Some(answer);
            }
            OpenProgram::None => {}
        }

        // A second question while a program starts starts one of its own, as in the original. The program
        // that answers last stays, unless the other one answers a question at that moment.
        let mut opened = self.open_program()?;
        let answer = timeout(PROBE_TIMEOUT, opened.ask()).await.ok()??;
        let mut open = self.open();
        if !matches!(*open, OpenProgram::Answering) && !*self.disposed.borrow() {
            *open = OpenProgram::Waiting(opened);
        }
        Some(answer)
    }

    /// Takes the open program out for a question. One that has ended counts as none.
    fn take_open(&self) -> OpenProgram<Starter::Program> {
        let mut open = self.open();
        let mut taken = std::mem::replace(&mut *open, OpenProgram::Answering);
        if let OpenProgram::Waiting(session) = &mut taken
            && session.program.has_ended()
        {
            taken = OpenProgram::None;
        }
        if matches!(taken, OpenProgram::None) {
            *open = OpenProgram::None;
        }
        taken
    }

    fn open_program(&self) -> Option<PowerShellSession<Starter::Program>> {
        for program in POWERSHELLS {
            let sentinel = format!("===KANGENTIC_PS_PROBE_END_{}===", Uuid::new_v4());
            let script = read_loop_script(&sentinel);
            let arguments = ["-NoProfile", "-NonInteractive", "-Command", &script];
            match self.starter.start(program, &arguments) {
                Ok(program) => {
                    return Some(PowerShellSession {
                        program,
                        sentinel,
                        output: String::new(),
                    });
                }
                Err(error) => {
                    let code = error.raw_os_error();
                    if code.is_some_and(|code| FINAL_START_ERRORS.contains(&code)) {
                        return None;
                    }
                }
            }
        }
        None
    }

    /// Ends the program, and the question that is open. Nothing is asked again.
    pub fn dispose(&self) {
        self.disposed.send_replace(true);
        // A question that is under way holds its program, and ends it itself.
        let mut open = self.open();
        if matches!(*open, OpenProgram::Waiting(_)) {
            *open = OpenProgram::None;
        }
    }
}

/// The script the open `PowerShell` runs. Each `Q` line writes the list and then the sentinel. An `EXIT` line,
/// or the end of its input, ends it.
///
/// A process it may not read does not end the loop, and `ReadLine` writes no prompt into the output, which
/// `Read-Host` would.
fn read_loop_script(sentinel: &str) -> String {
    format!(
        "$ErrorActionPreference = 'SilentlyContinue'; \
         while ($true) {{ \
         $cmd = [Console]::In.ReadLine(); \
         if ($null -eq $cmd -or $cmd -eq 'EXIT') {{ break }} \
         if ($cmd -eq 'Q') {{ \
         Get-CimInstance Win32_Process | Select-Object ProcessId,ParentProcessId,Name | ConvertTo-Csv -NoTypeInformation; \
         Write-Output '{sentinel}' \
         }} \
         }}"
    )
}

/// The list of processes, from one `ps` for each question.
pub struct PosixProcessTable<Starter> {
    starter: Starter,
}

impl<Starter: ProgramStarter> PosixProcessTable<Starter> {
    pub const fn new(starter: Starter) -> Self {
        Self { starter }
    }

    /// Every process, or an empty list when the question failed.
    pub async fn list_all(&self) -> Vec<ProcessInfo> {
        let answer = timeout(PROBE_TIMEOUT, self.ask()).await;
        answer.ok().flatten().unwrap_or_default()
    }

    async fn ask(&self) -> Option<Vec<ProcessInfo>> {
        let mut program = self
            .starter
            .start("ps", &["-A", "-o", "pid=,ppid=,comm="])
            .ok()?;
        let mut output = String::new();
        while let Some(piece) = program.read().await {
            output.push_str(&String::from_utf8_lossy(&piece));
        }
        program.succeeded().await.then(|| parse_posix_ps(&output))
    }
}

/// Starts real programs, with no window of their own.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemStarter;

/// A real program that runs.
#[derive(Debug)]
pub struct SystemProgram {
    child: Child,
    input: ChildStdin,
    output: ChildStdout,
}

impl ProgramStarter for SystemStarter {
    type Program = SystemProgram;

    fn start(&self, program: &str, arguments: &[&str]) -> io::Result<SystemProgram> {
        let mut command = Command::new(program);
        command
            .args(arguments)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command.spawn()?;
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(io::Error::other("the program has no input or output"));
        };
        Ok(SystemProgram {
            child,
            input,
            output,
        })
    }
}

impl RunningProgram for SystemProgram {
    async fn write(&mut self, text: &str) -> io::Result<()> {
        self.input.write_all(text.as_bytes()).await?;
        self.input.flush().await
    }

    async fn read(&mut self) -> Option<Vec<u8>> {
        let mut piece = vec![0; 64 * 1024];
        let length = self.output.read(&mut piece).await.ok()?;
        piece.truncate(length);
        (length > 0).then_some(piece)
    }

    fn has_ended(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }

    async fn succeeded(&mut self) -> bool {
        self.child.wait().await.is_ok_and(|status| status.success())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex as SyncMutex};

    use super::*;

    /// What a fake program does at each read.
    #[derive(Clone)]
    enum Reply {
        /// Prints this. `SENTINEL` stands for the one in its script.
        Print(&'static str),
        Hang,
        End,
    }

    /// A program and what it does, or the system's error when it does not start.
    type Start = Result<Vec<Reply>, i32>;

    const FILE_NOT_FOUND: i32 = 2;
    const ACCESS_DENIED: i32 = 5;

    /// Hands out programs that were written down before, and keeps a log.
    #[derive(Clone, Default)]
    struct Script {
        programs: Arc<SyncMutex<VecDeque<Start>>>,
        log: Arc<SyncMutex<Vec<String>>>,
    }

    struct FakeProgram {
        replies: VecDeque<Reply>,
        sentinel: String,
        ended: bool,
        log: Arc<SyncMutex<Vec<String>>>,
    }

    impl Script {
        fn new(programs: impl IntoIterator<Item = Start>) -> Self {
            let script = Self::default();
            script.programs.lock().unwrap().extend(programs);
            script
        }

        fn log(&self) -> Vec<String> {
            std::mem::take(&mut self.log.lock().unwrap())
        }
    }

    impl ProgramStarter for Script {
        type Program = FakeProgram;

        fn start(&self, program: &str, arguments: &[&str]) -> io::Result<FakeProgram> {
            self.log.lock().unwrap().push(format!("start {program}"));
            let start = self.programs.lock().unwrap().pop_front().unwrap();
            let replies = start.map_err(io::Error::from_raw_os_error)?;
            let script = arguments.last().unwrap();
            let sentinel = script
                .split("Write-Output '")
                .nth(1)
                .and_then(|rest| rest.split('\'').next());
            Ok(FakeProgram {
                replies: replies.into(),
                sentinel: sentinel.unwrap_or_default().to_owned(),
                ended: false,
                log: self.log.clone(),
            })
        }
    }

    impl RunningProgram for FakeProgram {
        async fn write(&mut self, text: &str) -> io::Result<()> {
            self.log
                .lock()
                .unwrap()
                .push(format!("write {}", text.trim_end()));
            Ok(())
        }

        async fn read(&mut self) -> Option<Vec<u8>> {
            tokio::task::yield_now().await;
            match self.replies.pop_front() {
                Some(Reply::Print(text)) => {
                    Some(text.replace("SENTINEL", &self.sentinel).into_bytes())
                }
                Some(Reply::Hang) => std::future::pending().await,
                Some(Reply::End) | None => {
                    self.ended = true;
                    None
                }
            }
        }

        fn has_ended(&mut self) -> bool {
            self.ended || matches!(self.replies.front(), Some(Reply::End))
        }

        async fn succeeded(&mut self) -> bool {
            !self.sentinel.is_empty() || !matches!(self.replies.front(), Some(Reply::Hang))
        }
    }

    impl Drop for FakeProgram {
        fn drop(&mut self) {
            self.log.lock().unwrap().push("ended".to_owned());
        }
    }

    const HEADER: &str = "\"ProcessId\",\"ParentProcessId\",\"Name\"\r\n";
    const NODE: &str = "\"ProcessId\",\"ParentProcessId\",\"Name\"\r\n\"100\",\"200\",\"node.exe\"\r\nSENTINEL\r\n";

    fn pids(list: &[ProcessInfo]) -> Vec<u32> {
        list.iter().map(|info| info.pid).collect()
    }

    /// The answer comes in pieces, and the program stays open for the next question.
    #[tokio::test(start_paused = true)]
    async fn one_program_answers_every_question() {
        let script = Script::new([Ok(vec![
            Reply::Print(HEADER),
            Reply::Print(
                "\"100\",\"200\",\"node.exe\"\r\n\"300\",\"100\",\"bash.exe\"\r\nSENTINEL\n",
            ),
            Reply::Print(NODE),
        ])]);
        let table = WindowsProcessTable::new(script.clone());
        assert_eq!(pids(&table.list_all().await), [100, 300]);
        assert_eq!(pids(&table.list_all().await), [100]);
        assert_eq!(script.log(), ["start pwsh.exe", "write Q", "write Q"]);
        table.dispose();
        table.dispose();
        assert!(table.list_all().await.is_empty());
        assert_eq!(script.log(), ["ended"]);
    }

    #[tokio::test(start_paused = true)]
    async fn the_older_powershell_is_tried_when_the_newer_does_not_start() {
        for error in [FILE_NOT_FOUND, ACCESS_DENIED] {
            let script = Script::new([
                Err(error),
                Ok(vec![Reply::Print(NODE)]),
                Err(error),
                Err(error),
            ]);
            let table = WindowsProcessTable::new(script.clone());
            assert_eq!(pids(&table.list_all().await), [100]);
            assert_eq!(
                script.log(),
                ["start pwsh.exe", "start powershell.exe", "write Q"]
            );
            let table = WindowsProcessTable::new(script);
            assert!(table.list_all().await.is_empty());
        }
        for error in FINAL_START_ERRORS {
            let script = Script::new([Err(error)]);
            let table = WindowsProcessTable::new(script.clone());
            assert!(table.list_all().await.is_empty());
            assert_eq!(script.log(), ["start pwsh.exe"]);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_program_that_hangs_or_ends_is_replaced_at_the_next_question() {
        let script = Script::new([
            Ok(vec![Reply::Print(NODE), Reply::Hang]),
            Ok(vec![Reply::Print(HEADER), Reply::End]),
            Ok(vec![Reply::Print(NODE), Reply::End]),
            Ok(vec![Reply::Print(NODE)]),
        ]);
        let table = WindowsProcessTable::new(script.clone());
        let mut answers = Vec::new();
        for _ in 0..5 {
            answers.push(table.list_all().await.len());
        }
        assert_eq!(answers, [1, 0, 0, 1, 1]);
        let starts = script
            .log()
            .iter()
            .filter(|line| line.starts_with("start"))
            .count();
        assert_eq!(starts, 4);
    }

    #[tokio::test(start_paused = true)]
    async fn a_second_question_is_answered_only_while_the_program_starts() {
        let script = Script::new([
            Ok(vec![Reply::Print(NODE), Reply::Print(NODE)]),
            Ok(vec![Reply::Print(NODE), Reply::Print(NODE)]),
        ]);
        let table = WindowsProcessTable::new(script.clone());
        let (first, second) = tokio::join!(table.list_all(), table.list_all());
        assert_eq!([first.len(), second.len()], [1, 1]);
        assert_eq!(
            script.log(),
            [
                "start pwsh.exe",
                "write Q",
                "start pwsh.exe",
                "write Q",
                "ended"
            ]
        );
        let (first, second) = tokio::join!(table.list_all(), table.list_all());
        assert_eq!([first.len(), second.len()], [1, 0]);
    }

    #[tokio::test(start_paused = true)]
    async fn dispose_ends_the_open_questions() {
        let hangs = || Ok(vec![Reply::Print(NODE), Reply::Hang]);
        let script = Script::new([hangs(), Ok(vec![Reply::Hang]), Ok(vec![Reply::Hang])]);
        let table = WindowsProcessTable::new(script.clone());
        assert_eq!(table.list_all().await.len(), 1);
        table.dispose();
        assert_eq!(script.log(), ["start pwsh.exe", "write Q", "ended"]);

        let table = WindowsProcessTable::new(script.clone());
        let started = tokio::time::Instant::now();
        let (open, second, ()) = tokio::join!(table.list_all(), table.list_all(), async {
            table.dispose()
        });
        assert!(open.is_empty() && second.is_empty());
        assert_eq!(started.elapsed(), Duration::ZERO);
        assert_eq!(
            script.log().iter().filter(|line| *line == "ended").count(),
            2
        );
    }

    #[tokio::test(start_paused = true)]
    async fn ps_answers_once() {
        let rows = Reply::Print("  10 1 /bin/bash\n  20 10 node\n");
        let script = Script::new([
            Ok(vec![rows.clone()]),
            Ok(vec![rows.clone(), Reply::End, Reply::Hang]),
            Ok(vec![rows, Reply::Hang]),
            Err(FILE_NOT_FOUND),
        ]);
        let table = PosixProcessTable::new(script.clone());
        assert_eq!(pids(&table.list_all().await), [10, 20]);
        let started = tokio::time::Instant::now();
        for _ in 0..3 {
            assert!(table.list_all().await.is_empty());
        }
        // One of the three never ends, and is given up after a second and a half.
        let waited = started.elapsed();
        assert!(waited >= Duration::from_millis(1500) && waited < Duration::from_millis(1600));
        assert_eq!(
            script.log().iter().filter(|line| *line == "ended").count(),
            3
        );
    }

    /// `_buildReadLoopScript`, whose recording holds the text.
    #[test]
    fn the_script_is_the_one_the_original_runs() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "read-loop-script") {
            case.assert_returns(&read_loop_script(&case.argument::<String>(0)));
        }
    }

    #[tokio::test]
    #[ignore = "needs the VM"]
    async fn the_real_programs_list_this_process() {
        let own = std::process::id();
        if cfg!(windows) {
            let table = WindowsProcessTable::new(SystemStarter);
            for _ in 0..2 {
                assert!(pids(&table.list_all().await).contains(&own));
            }
            table.dispose();
        } else {
            let table = PosixProcessTable::new(SystemStarter);
            assert!(pids(&table.list_all().await).contains(&own));
        }
    }
}
