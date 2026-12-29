//! Terminals on Windows: a pseudo console, and the program that runs in it.
//!
//! Three threads belong to each terminal. One reads, one writes, one waits for the program to end. None of them
//! decides anything. A console is closed on a thread of its own, because older Windows waits there until the
//! last output is read.
//!
//! Only a kill closes a console. After a shell that ended by itself it stays until this process ends, because
//! closing it would end every program that shell left in it. node-pty forgets such a console, and never closes it.
//! The newer console (`console_library`) ends by itself with the last of them.

use std::cell::RefCell;
use std::fs::File;
use std::io::{self, Read, Write};
use std::mem::ManuallyDrop;
use std::os::windows::fs::MetadataExt;
use std::os::windows::io::{AsHandle, AsRawHandle, FromRawHandle, OwnedHandle};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc as std_mpsc;
use std::thread;

use kangentic_agent_common::Platform;
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_pty_lifecycle::spawn::exited_console_input::console_process_to_end;
use kangentic_remote_link::error::RemoteError;
use kangentic_run_guard::Fence;
use tokio::sync::{mpsc, oneshot};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_DIRECTORY;
use windows::Win32::System::Console::{COORD, HPCON, SetConsoleCtrlHandler};
use windows::Win32::System::Pipes::CreatePipe;
use windows::Win32::System::Threading::{
    CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, INFINITE, InitializeProcThreadAttributeList,
    LPPROC_THREAD_ATTRIBUTE_LIST, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_INFORMATION,
    STARTF_USESTDHANDLES, STARTUPINFOEXW, UpdateProcThreadAttribute, WaitForSingleObject,
};
use windows::core::{Error as WindowsError, HSTRING, PCWSTR, PWSTR};

use super::command_line::{check_program, command_line};
use super::console_library::Console;
use super::first_question::{ANSWER, FirstQuestion};
use super::{READ_BYTES, READS_AHEAD, check_size, cut_size, size_or_default};
use crate::core::terminal::{
    StartFailure, StartedTerminal, Terminal, TerminalExit, TerminalFeed, TerminalStart,
};

/// The room of each pipe to a console.
const PIPE_BYTES: u32 = 128 * 1024;

/// The program that was started in a console, held on to so that its number stays its own.
struct Shell {
    process: OwnedHandle,
    pid: u32,
    has_exited: AtomicBool,
}

impl Shell {
    /// Waits for it, and says how it ended.
    fn wait(&self) -> i64 {
        let mut code = 0;
        // SAFETY: the process is held open by `self`, and `code` lives through the call that fills it.
        unsafe {
            WaitForSingleObject(raw(&self.process), INFINITE);
            // The process has ended and is held open. Were this to fail, the code would read as 0.
            GetExitCodeProcess(raw(&self.process), &raw mut code).ok();
        }
        self.has_exited.store(true, Ordering::SeqCst);
        i64::from(code.cast_signed())
    }

    fn end(&self) {
        if console_process_to_end(self.pid, self.has_exited.load(Ordering::SeqCst)).is_some() {
            // A program that is gone already is what this wants.
            Fence::here()
                .end_held(self.pid, self.process.as_handle())
                .ok();
        }
    }
}

fn raw(handle: &OwnedHandle) -> HANDLE {
    HANDLE(handle.as_raw_handle())
}

/// The end to read from and the end to write to.
fn pipe() -> windows::core::Result<(OwnedHandle, OwnedHandle)> {
    let (mut reader, mut writer) = (HANDLE::default(), HANDLE::default());
    // SAFETY: both handles live through the call. When it succeeds they are open, and only these two values
    // take them.
    unsafe {
        CreatePipe(&raw mut reader, &raw mut writer, None, PIPE_BYTES)?;
        Ok((
            OwnedHandle::from_raw_handle(reader.0),
            OwnedHandle::from_raw_handle(writer.0),
        ))
    }
}

/// The list that puts a new process into a console.
struct ConsoleAttribute(Vec<usize>);

impl ConsoleAttribute {
    fn new(console: &Console) -> windows::core::Result<Self> {
        let mut bytes = 0;
        // Fails, and tells how much room the list needs.
        // SAFETY: without a list it only writes `bytes`.
        unsafe { InitializeProcThreadAttributeList(None, 1, None, &raw mut bytes) }.ok();
        let mut room = vec![0_usize; bytes.div_ceil(size_of::<usize>())];
        let list = LPPROC_THREAD_ATTRIBUTE_LIST(room.as_mut_ptr().cast());
        // SAFETY: `list` has the room the system asked for, aligned for a pointer.
        unsafe { InitializeProcThreadAttributeList(Some(list), 1, None, &raw mut bytes) }?;
        let attribute = Self(room);
        let value = std::ptr::with_exposed_provenance(console.handle.0.cast_unsigned());
        // SAFETY: the list was made just now, and this attribute takes the console itself as its value.
        unsafe {
            UpdateProcThreadAttribute(
                list,
                0,
                PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
                Some(value),
                size_of::<HPCON>(),
                None,
                None,
            )
        }?;
        Ok(attribute)
    }

    fn list(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        LPPROC_THREAD_ATTRIBUTE_LIST(self.0.as_mut_ptr().cast())
    }
}

impl Drop for ConsoleAttribute {
    fn drop(&mut self) {
        // SAFETY: the list was made in `new`, and is not used after this.
        unsafe { DeleteProcThreadAttributeList(self.list()) };
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// `KEY=value` with a zero after each, and one more at the end.
fn environment_block(env: &Environment) -> Vec<u16> {
    let mut block: Vec<u16> = env
        .iter()
        .flat_map(|(name, value)| wide(&format!("{name}={value}")))
        .collect();
    if block.is_empty() {
        block.push(0);
    }
    block.push(0);
    block
}

fn start_shell(
    console: &Console,
    line: &str,
    folder: &str,
    env: &Environment,
) -> windows::core::Result<Shell> {
    let mut attribute = ConsoleAttribute::new(console)?;
    let mut startup = STARTUPINFOEXW {
        lpAttributeList: attribute.list(),
        ..STARTUPINFOEXW::default()
    };
    startup.StartupInfo.cb = u32::try_from(size_of::<STARTUPINFOEXW>()).unwrap_or(u32::MAX);
    // Without the flag the program would get the handles of this process.
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    let mut line = wide(line);
    let env = environment_block(env);
    let mut started = PROCESS_INFORMATION::default();
    // SAFETY: every pointer is to a value that lives through the call. `line` may be written to, the texts
    // end with a zero and the environment with two, and `startup` says its own size. The process and thread
    // it opens belong to the two values that take them.
    unsafe {
        CreateProcessW(
            PCWSTR::null(),
            Some(PWSTR(line.as_mut_ptr())),
            None,
            None,
            false,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
            Some(env.as_ptr().cast()),
            &HSTRING::from(folder),
            &raw const startup.StartupInfo,
            &raw mut started,
        )?;
        drop(OwnedHandle::from_raw_handle(started.hThread.0));
        Ok(Shell {
            process: OwnedHandle::from_raw_handle(started.hProcess.0),
            pid: started.dwProcessId,
            has_exited: AtomicBool::new(false),
        })
    }
}

/// The number Windows gave, without what the result type puts around it.
fn code_of(error: &WindowsError) -> u32 {
    error.code().0.cast_unsigned() & 0xffff
}

fn refused(message: impl Into<String>) -> StartFailure {
    StartFailure::Refused(RemoteError::new(message))
}

fn no_console<E>(_: E) -> StartFailure {
    refused("Cannot launch conpty")
}

/// Reads until the console is closed. What nobody takes is dropped, because a console that cannot print does
/// not close.
fn read_output(mut from: impl Read, output: &mpsc::Sender<Vec<u8>>, mut asking: Option<Asking>) {
    let mut buffer = vec![0; READ_BYTES];
    while let Ok(length @ 1..) = from.read(&mut buffer) {
        let mut printed = buffer[..length].to_vec();
        if let Some(Asking { question, input }) = &mut asking {
            let (rest, is_asked) = question.take_out(printed);
            printed = rest;
            if is_asked {
                // A terminal that was closed meanwhile needs no answer.
                let _ = input.send(ANSWER.to_owned());
                // The writer ends when nobody can type any more, so this has to go too.
                asking = None;
            }
        }
        if !printed.is_empty() {
            // With nobody there to take it, reading goes on all the same, so that the console can
            // close.
            let _ = output.blocking_send(printed);
        }
    }
    let rest = asking.map(|asking| asking.question.rest());
    if let Some(rest) = rest.filter(|rest| !rest.is_empty()) {
        // Nobody takes the output any more.
        let _ = output.blocking_send(rest);
    }
}

/// For a console that asks something before it does anything.
struct Asking {
    question: FirstQuestion,
    input: std_mpsc::Sender<String>,
}

fn asking(console: &Console, input: &std_mpsc::Sender<String>) -> Option<Asking> {
    console.asks_first().then(|| Asking {
        question: FirstQuestion::default(),
        input: input.clone(),
    })
}

/// Writes until the terminal lets go of its input or a write fails.
fn write_input(
    mut to: impl Write,
    input: &std_mpsc::Receiver<String>,
    is_open: &AtomicBool,
    failed: oneshot::Sender<io::Error>,
) {
    for text in input {
        if let Err(error) = to.write_all(text.as_bytes()) {
            is_open.store(false, Ordering::SeqCst);
            let _ = failed.send(error);
            return;
        }
    }
}

fn on_a_thread(name: &str, work: impl FnOnce() + Send + 'static) -> io::Result<()> {
    thread::Builder::new()
        .name(format!("kangentic-terminal-{name}"))
        .spawn(work)
        .map(drop)
}

struct ConsoleTerminal {
    is_newer: bool,
    shell: Arc<Shell>,
    console: RefCell<Option<Console>>,
    input: RefCell<Option<std_mpsc::Sender<String>>>,
    is_open: Arc<AtomicBool>,
}

impl ConsoleTerminal {
    fn close(&self) {
        self.input.take();
        let Some(console) = self.console.take() else {
            return;
        };
        // From here on only the thread closes it. Where there is none it stays, because closing it here could wait
        // for output that nobody but this thread takes.
        let console = ManuallyDrop::new(console);
        if self.shell.has_exited.load(Ordering::SeqCst) {
            return;
        }
        let shell = Arc::clone(&self.shell);
        let closed = on_a_thread("close", move || {
            drop(ManuallyDrop::into_inner(console));
            shell.end();
        });
        if let Err(error) = closed {
            tracing::warn!("[pty-host] no thread to close a console on: {error}");
            self.shell.end();
        }
    }
}

impl Terminal for ConsoleTerminal {
    fn pid(&self) -> u32 {
        self.shell.pid
    }

    fn write(&self, data: &str) -> io::Result<()> {
        let input = self.input.borrow();
        let sent = input.as_ref().map(|input| input.send(data.to_owned()));
        match sent {
            Some(Ok(())) => Ok(()),
            _ => Err(io::ErrorKind::BrokenPipe.into()),
        }
    }

    fn is_open(&self) -> bool {
        self.input.borrow().is_some() && self.is_open.load(Ordering::SeqCst)
    }

    fn resize(&self, columns: u32, rows: u32) -> io::Result<()> {
        check_size(columns, rows)?;
        if self.shell.has_exited.load(Ordering::SeqCst) {
            return Err(io::Error::other(
                "Cannot resize a pty that has already exited",
            ));
        }
        if let Some(console) = &*self.console.borrow() {
            console.resize(console_size(columns, rows));
        }
        Ok(())
    }

    fn kill(&self) -> Result<(), RemoteError> {
        self.close();
        Ok(())
    }

    fn release(&self) {
        self.close();
    }

    fn asks_the_host(&self) -> bool {
        self.is_newer
    }
}

fn console_size(columns: u32, rows: u32) -> COORD {
    COORD {
        X: cut_size(columns).cast_signed(),
        Y: cut_size(rows).cast_signed(),
    }
}

/// `file_exists`. It looks at a link itself, because the alias of an app from the store leads nowhere a program
/// may look.
fn is_file(path: &str) -> bool {
    let found = std::fs::symlink_metadata(path);
    found.is_ok_and(|found| found.file_attributes() & FILE_ATTRIBUTE_DIRECTORY.0 == 0)
}

/// `new WindowsPtyAgent(...)` and the connection it makes.
pub fn start_terminal(start: &TerminalStart<'_>) -> Result<StartedTerminal, StartFailure> {
    let file = if start.file.is_empty() {
        "cmd.exe"
    } else {
        start.file
    };
    let search_path = std::env::var("Path").ok();
    check_program(file, search_path.as_deref(), &is_file).map_err(refused)?;
    let line = command_line(file, start.args);
    let folder = Platform::Windows.resolve(&[start.cwd]);
    let (columns, rows) = size_or_default(start.columns, start.rows);

    let (console_input, input) = pipe().map_err(no_console)?;
    let (output, console_output) = pipe().map_err(no_console)?;
    let size = console_size(columns, rows);
    let console =
        Console::new(size, raw(&console_input), raw(&console_output)).map_err(no_console)?;
    // A program that ignores Ctrl+C hands that on to what it starts. If this fails, the shell may ignore it too, and starts
    // all the same.
    // SAFETY: it takes no pointer.
    unsafe { SetConsoleCtrlHandler(None, false) }.ok();
    let shell = start_shell(&console, &line, &folder, start.env).map_err(|error| {
        StartFailure::NotStarted {
            code: code_of(&error),
        }
    })?;
    drop((console_input, console_output));
    // Windows takes a program of its Store out of every job. Nothing could end such a shell later. Closing its console, which the
    // way out does, ends it now.
    let fence = Fence::here();
    if fence.is_of_a_preview() && !fence.holds(shell.process.as_handle()) {
        return Err(refused("the shell did not start inside the preview"));
    }
    console.let_end_with_its_programs();

    let shell = Arc::new(shell);
    let is_open = Arc::new(AtomicBool::new(true));
    let (text, texts) = std_mpsc::channel();
    let asking = asking(&console, &text);
    // From here on, whatever goes wrong closes the console, because the terminal does when it is dropped.
    let terminal = ConsoleTerminal {
        is_newer: console.asks_first(),
        shell: Arc::clone(&shell),
        console: RefCell::new(Some(console)),
        input: RefCell::new(Some(text)),
        is_open: Arc::clone(&is_open),
    };
    let (chunk, chunks) = mpsc::channel(READS_AHEAD);
    let (exit, exited) = oneshot::channel();
    let (failure, input_failed) = oneshot::channel();
    let no_thread = |error: io::Error| refused(error.to_string());
    on_a_thread("read", move || {
        read_output(File::from(output), &chunk, asking)
    })
    .map_err(no_thread)?;
    on_a_thread("write", move || {
        write_input(File::from(input), &texts, &is_open, failure);
    })
    .map_err(no_thread)?;
    on_a_thread("wait", move || {
        let code = shell.wait();
        let _ = exit.send(TerminalExit { code, signal: None });
    })
    .map_err(no_thread)?;
    Ok(StartedTerminal {
        terminal: Rc::new(terminal),
        feed: TerminalFeed {
            output: chunks,
            exited,
            input_failed,
        },
    })
}

impl Drop for ConsoleTerminal {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use std::os::windows::io::AsRawHandle;
    use std::sync::Mutex;
    use std::time::Duration;

    use super::super::console_library::tests::MadeUp;
    use super::*;
    use crate::protocol::RawArguments;

    /// Takes so many writes, then fails.
    struct Pipe {
        room: usize,
        written: Arc<Mutex<Vec<String>>>,
    }

    impl Write for Pipe {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if self.room == 0 {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            self.room -= 1;
            let text = String::from_utf8(bytes.to_vec()).unwrap();
            self.written.lock().unwrap().push(text);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_failed_write_closes_the_input_and_is_told_once() {
        let (text, texts) = std_mpsc::channel();
        for line in ["one", "two", "three", "four"] {
            text.send(line.to_owned()).unwrap();
        }
        let written = Arc::default();
        let pipe = Pipe {
            room: 2,
            written: Arc::clone(&written),
        };
        let is_open = AtomicBool::new(true);
        let (failure, mut failed) = oneshot::channel();
        write_input(pipe, &texts, &is_open, failure);
        assert_eq!(*written.lock().unwrap(), ["one", "two"]);
        assert!(!is_open.load(Ordering::SeqCst));
        assert_eq!(failed.try_recv().unwrap().kind(), io::ErrorKind::BrokenPipe);
    }

    #[test]
    fn output_is_read_to_its_end_when_nobody_takes_it() {
        // A console waits to close until its output is read.
        let (chunk, chunks) = mpsc::channel(1);
        drop(chunks);
        let printed = vec![b'x'; READ_BYTES * 3];
        let mut rest = printed.as_slice();
        read_output(&mut rest, &chunk, None);
        assert!(rest.is_empty());
    }

    #[test]
    fn a_console_that_asks_first_gets_one_answer_and_nobody_sees_the_question() {
        let (chunk, mut chunks) = mpsc::channel(READS_AHEAD);
        let (text, texts) = std_mpsc::channel();
        let asking = Asking {
            question: FirstQuestion::default(),
            input: text,
        };
        read_output(&b"\x1b[c\x1b[?1004hPS> \x1b[c"[..], &chunk, Some(asking));
        assert_eq!(chunks.try_recv().unwrap(), b"\x1b[?1004hPS> \x1b[c");
        // The other end is gone, so the writer would end here.
        assert_eq!(texts.into_iter().collect::<Vec<_>>(), ["\x1b[?1;2c"]);
    }

    #[test]
    fn a_console_that_ends_inside_its_question_shows_what_was_held_back() {
        let (chunk, mut chunks) = mpsc::channel(READS_AHEAD);
        let (text, texts) = std_mpsc::channel();
        let asking = Asking {
            question: FirstQuestion::default(),
            input: text,
        };
        read_output(&b"PS> \x1b["[..], &chunk, Some(asking));
        assert_eq!(chunks.try_recv().unwrap(), b"PS> ");
        assert_eq!(chunks.try_recv().unwrap(), b"\x1b[");
        assert_eq!(texts.into_iter().count(), 0, "it never asked");
    }

    #[test]
    fn an_environment_ends_with_two_zeros() {
        let env = [("A", "1"), ("B", "")].map(|(name, value)| (name.to_owned(), value.to_owned()));
        let units: Vec<u16> = "A=1\0B=\0\0".encode_utf16().collect();
        assert_eq!(environment_block(&env.into_iter().collect()), units);
        assert_eq!(environment_block(&Environment::default()), [0, 0]);
    }

    /// A terminal over a console that is made up, and a shell that is a plain file: nothing can end that.
    fn terminal_over(console: Option<Console>, has_exited: bool) -> ConsoleTerminal {
        let file = tempfile::tempfile().unwrap();
        let (text, texts) = std_mpsc::channel();
        // Nobody reads it, and it is there until the test ends.
        std::mem::forget(texts);
        ConsoleTerminal {
            is_newer: console.as_ref().is_some_and(Console::asks_first),
            shell: Arc::new(Shell {
                process: OwnedHandle::from(file),
                pid: 41,
                has_exited: AtomicBool::new(has_exited),
            }),
            console: RefCell::new(console),
            input: RefCell::new(Some(text)),
            is_open: Arc::new(AtomicBool::new(true)),
        }
    }

    // runs-here: its console and its shell are made up.
    #[test]
    fn a_kill_closes_the_console_once_and_takes_no_input_after_it() {
        let made_up = MadeUp::consoles();
        let terminal = terminal_over(Some(made_up.console()), false);
        assert_eq!(terminal.pid(), 41);
        assert!(terminal.asks_the_host() && terminal.is_open());
        terminal.write("dir\r").unwrap();
        terminal.resize(65_536 + 132, 50).unwrap();
        // The shell ends with its console, so nobody has to end it.
        let (closed, was_closed) = std_mpsc::channel();
        let shell = Arc::clone(&terminal.shell);
        made_up.when_closed(move || {
            shell.has_exited.store(true, Ordering::SeqCst);
            closed
                .send(thread::current().name().map(str::to_owned))
                .unwrap();
        });
        terminal.kill().unwrap();
        // Not on this thread, which could be the one that has to take the last output.
        let by = was_closed.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(by.as_deref(), Some("kangentic-terminal-close"));
        assert!(!terminal.is_open());
        let error = terminal.write("dir\r").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
        terminal.kill().unwrap();
        terminal.release();
        drop(terminal);
        assert_eq!(
            made_up.asked(),
            ["create 80x24", "resize to 132x50", "close"]
        );
    }

    /// Closing it would end what the shell left running in it.
    // runs-here: its console and its shell are made up.
    #[test]
    fn the_console_of_a_shell_that_ended_by_itself_stays() {
        let made_up = MadeUp::consoles();
        let terminal = terminal_over(Some(made_up.console()), true);
        assert!(terminal.is_open());
        let refused = |columns, rows| terminal.resize(columns, rows).unwrap_err().to_string();
        let words = "Cannot resize a pty that has already exited";
        assert_eq!(refused(80, 24), words);
        // As in node-pty, a size with nothing in it is refused first.
        assert_eq!(refused(0, 24), check_size(0, 24).unwrap_err().to_string());
        terminal.release();
        assert!(!terminal.is_open());
        drop(terminal);
        assert_eq!(made_up.asked(), ["create 80x24"]);
    }

    // runs-here: its shell is made up and has ended.
    #[test]
    fn a_terminal_whose_input_failed_is_not_open() {
        let terminal = terminal_over(None, true);
        assert!(terminal.is_open() && !terminal.asks_the_host());
        terminal.is_open.store(false, Ordering::SeqCst);
        assert!(!terminal.is_open());
        assert!(terminal.shell.has_exited.load(Ordering::SeqCst));
    }

    #[test]
    fn a_pipe_takes_as_much_as_it_has_room_for_without_a_reader() {
        let (reader, writer) = pipe().unwrap();
        let sent = vec![b'x'; PIPE_BYTES as usize];
        File::from(writer).write_all(&sent).unwrap();
        let mut read = Vec::new();
        File::from(reader).read_to_end(&mut read).unwrap();
        assert_eq!(read, sent);
    }

    // runs-here: Windows finds no such program, so nothing starts.
    #[test]
    fn a_program_that_is_not_there_does_not_start() {
        let made_up = MadeUp::consoles();
        let console = made_up.console();
        let folder = std::env::temp_dir();
        let folder = folder.to_str().unwrap();
        let begin = |line| start_shell(&console, line, folder, &Environment::default());
        let error = begin(r"C:\no\such\program.exe").err().unwrap();
        // `ERROR_FILE_NOT_FOUND`
        assert_eq!(code_of(&error), 2);
        let failure = no_console(error);
        assert_eq!(failure, refused("Cannot launch conpty"));
    }

    fn failure_to_start(file: &str, args: &str, folder: &str) -> Option<StartFailure> {
        let args = RawArguments::Line(args.to_owned());
        let env = Environment::default();
        let started = start_terminal(&TerminalStart {
            file,
            args: &args,
            cwd: folder,
            env: &env,
            columns: 0,
            rows: 0,
            name: "xterm",
        });
        started.err()
    }

    // runs-here: none of these is a program, so nothing starts.
    #[test]
    fn says_why_a_terminal_did_not_start() {
        let made_up = MadeUp::consoles();
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path().to_str().unwrap();
        let none = format!(r"{folder}\none.exe");
        assert_eq!(
            failure_to_start(&none, "", folder),
            Some(refused(format!("File not found: {none}")))
        );
        assert_eq!(
            failure_to_start(folder, "", folder),
            Some(refused(format!("File not found: {folder}")))
        );
        assert!(made_up.asked().is_empty());

        // `ERROR_BAD_EXE_FORMAT` or `ERROR_EXE_MACHINE_TYPE_MISMATCH`, by the version of Windows. The console was there
        // by then, and is closed again.
        let text = format!(r"{folder}\text.exe");
        std::fs::write(&text, "no program").unwrap();
        let failure = failure_to_start(&text, "", folder).unwrap();
        let is_no_program = matches!(failure, StartFailure::NotStarted { code: 193 | 216 });
        assert!(is_no_program, "{failure:?}");
        assert_eq!(made_up.asked(), ["create 80x24", "close"]);
    }

    #[test]
    fn a_handle_stays_the_same_for_windows() {
        let file = OwnedHandle::from(tempfile::tempfile().unwrap());
        assert_eq!(raw(&file).0, file.as_raw_handle());
    }

    #[test]
    fn what_was_taken_for_the_question_is_printed_when_nothing_follows() {
        let made_up = MadeUp::consoles();
        let (chunk, mut chunks) = mpsc::channel(READS_AHEAD);
        let (text, texts) = std_mpsc::channel();
        let asking = asking(&made_up.console(), &text);
        assert!(asking.is_some());
        drop(text);
        read_output(&b"\x1b["[..], &chunk, asking);
        assert_eq!(chunks.try_recv().unwrap(), b"\x1b[");
        assert!(texts.recv().is_err());
    }
}
