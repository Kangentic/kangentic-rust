//! Terminals of the real system. Each test starts a shell, so nearly all of them run in the VM only.

use std::rc::Rc;
use std::time::Duration;

use kangentic_agent_common::shared::child_env::{Environment, process_environment};
use kangentic_pty_host::core::terminal::{
    StartFailure, StartedTerminal, Terminal, TerminalExit, TerminalFeed, TerminalStart,
    TerminalStarter,
};
use kangentic_pty_host::protocol::RawArguments;
use kangentic_pty_host::system_terminals::SystemTerminals;
use tokio::task::LocalSet;
use tokio::time::timeout;

const LIMIT: Duration = Duration::from_secs(20);

/// A shell that runs one line, or waits for lines when there is none.
fn shell(line: Option<&str>) -> (&'static str, RawArguments) {
    let (file, flag) = if cfg!(windows) {
        ("cmd.exe", "/c")
    } else {
        ("sh", "-c")
    };
    let args = line.map(|line| vec![flag.to_owned(), line.to_owned()]);
    (file, RawArguments::List(args.unwrap_or_default()))
}

fn start_in(folder: &str, line: Option<&str>) -> Result<StartedTerminal, StartFailure> {
    let (file, args) = shell(line);
    let env: Environment = process_environment();
    SystemTerminals.start(TerminalStart {
        file,
        args: &args,
        cwd: folder,
        env: &env,
        columns: 100,
        rows: 30,
        name: "xterm-256color",
    })
}

fn start(line: Option<&str>) -> (Rc<dyn Terminal>, TerminalFeed) {
    let folder = std::env::temp_dir();
    let started = start_in(folder.to_str().unwrap(), line);
    let StartedTerminal { terminal, feed } =
        started.map_err(|failure| format!("{failure:?}")).unwrap();
    (terminal, feed)
}

/// Reads until the text was printed.
async fn read_until(feed: &mut TerminalFeed, text: &str) -> String {
    let mut printed = String::new();
    let reading = async {
        while !printed.contains(text) {
            let chunk = feed.output.recv().await.unwrap();
            printed.push_str(&String::from_utf8_lossy(&chunk));
        }
    };
    timeout(LIMIT, reading).await.unwrap();
    printed
}

async fn exit_of(feed: &mut TerminalFeed) -> TerminalExit {
    timeout(LIMIT, &mut feed.exited).await.unwrap().unwrap()
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn a_program_prints_and_its_code_is_told() {
    LocalSet::new()
        .run_until(async {
            let (terminal, mut feed) = start(Some("echo over-here&& exit 3"));
            assert!(terminal.pid() > 0);
            read_until(&mut feed, "over-here").await;
            assert_eq!(exit_of(&mut feed).await.code, 3);
            assert!(terminal.resize(80, 24).is_err() || cfg!(unix));
            terminal.release();
        })
        .await;
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn a_shell_takes_input_and_a_new_size_and_ends_when_it_is_killed() {
    LocalSet::new()
        .run_until(async {
            let (terminal, mut feed) = start(None);
            terminal.resize(132, 40).unwrap();
            let line = if cfg!(windows) {
                "mode con\r"
            } else {
                "stty size\r"
            };
            terminal.write(line).unwrap();
            read_until(&mut feed, "132").await;
            terminal.kill().unwrap();
            let exit = exit_of(&mut feed).await;
            assert_eq!(exit.signal, if cfg!(unix) { Some(1) } else { None });
        })
        .await;
}

/// What a terminal says after its program has ended by itself.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_terminal_whose_program_has_ended_takes_no_size_and_a_kill_does_nothing() {
    LocalSet::new()
        .run_until(async {
            let (terminal, mut feed) = start(Some("echo over-here"));
            assert!(terminal.is_open());
            read_until(&mut feed, "over-here").await;
            assert_eq!(exit_of(&mut feed).await.code, 0);
            assert!(terminal.resize(0, 24).is_err());
            terminal.kill().unwrap();
            terminal.release();
            terminal.kill().unwrap();
            if cfg!(unix) {
                // Its output ends once nothing holds the terminal open any more.
                let rest = async { while feed.output.recv().await.is_some() {} };
                timeout(LIMIT, rest).await.unwrap();
                let closed = async {
                    while terminal.is_open() {
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                };
                timeout(LIMIT, closed).await.unwrap();
                let error = terminal.resize(80, 24).unwrap_err().to_string();
                assert_eq!(error, "ioctl(2) failed, EBADF");
            }
            assert!(!terminal.is_open());
            assert!(terminal.write("late\r").is_err());
        })
        .await;
}

/// On a busy computer node-pty loses the end of a long output, when the program ends before all of it was read.
#[cfg(unix)]
#[tokio::test]
#[ignore = "needs the VM"]
async fn what_was_printed_last_is_not_lost() {
    use std::fmt::Write;

    const LINE: &str = "i=0; while [ $i -lt 3000 ]; do echo \"line $i\"; i=$((i+1)); done";
    LocalSet::new()
        .run_until(async {
            let started: Vec<_> = (0..8).map(|_| start(Some(LINE))).collect();
            let expected = (0..3000).fold(String::new(), |mut lines, line| {
                write!(lines, "line {line}\r\n").unwrap();
                lines
            });
            for (_terminal, mut feed) in started {
                let mut printed = Vec::new();
                let reading = async {
                    while let Some(chunk) = feed.output.recv().await {
                        printed.extend(chunk);
                    }
                };
                timeout(LIMIT, reading).await.unwrap();
                assert_eq!(exit_of(&mut feed).await.code, 0);
                assert!(printed == expected.as_bytes(), "{} bytes", printed.len());
            }
        })
        .await;
}

/// With no folder a program starts in the one of the host.
#[cfg(unix)]
#[tokio::test]
#[ignore = "needs the VM"]
async fn no_folder_is_the_one_of_the_host() {
    LocalSet::new()
        .run_until(async {
            let started = start_in("", Some("pwd"));
            let StartedTerminal { mut feed, .. } = started.map_err(|_| "no start").unwrap();
            let here = std::env::current_dir().unwrap();
            read_until(&mut feed, here.to_str().unwrap()).await;
            assert_eq!(exit_of(&mut feed).await.code, 0);
        })
        .await;
}

/// As in node-pty, a terminal that names no program is one of `cmd.exe`.
// runs-here: cmd prints its version, and ends by itself.
#[cfg(windows)]
#[tokio::test]
async fn no_program_is_the_one_of_windows() {
    let folder = std::env::temp_dir();
    let started = SystemTerminals.start(TerminalStart {
        file: "",
        args: &RawArguments::List(vec![
            "/d".to_owned(),
            "/c".to_owned(),
            "ver&exit 4".to_owned(),
        ]),
        cwd: folder.to_str().unwrap(),
        env: &process_environment(),
        columns: 100,
        rows: 30,
        name: "xterm-256color",
    });
    let StartedTerminal { terminal, mut feed } = started.map_err(|_| "no start").unwrap();
    read_until(&mut feed, "Microsoft Windows").await;
    let exit = exit_of(&mut feed).await;
    assert_eq!((exit.code, exit.signal), (4, None));
    assert!(terminal.is_open());
    let error = terminal.resize(80, 24).unwrap_err().to_string();
    assert_eq!(error, "Cannot resize a pty that has already exited");
    terminal.release();
    assert!(!terminal.is_open());
}

/// An agent whose shell is gone can still be asked to exit until the input is let go of, and what the shell left
/// running goes on in its console after that too.
#[cfg(windows)]
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_console_takes_input_after_its_shell_has_ended_until_it_is_released() {
    LocalSet::new()
        .run_until(async {
            let (terminal, mut feed) = start(Some("start /b ping -n 6 127.0.0.1"));
            exit_of(&mut feed).await;
            assert!(terminal.is_open());
            terminal.write("\r").unwrap();
            terminal.release();
            assert!(!terminal.is_open());
            // The last lines of the ping, some seconds after the release.
            read_until(&mut feed, "Average").await;
        })
        .await;
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn a_folder_that_is_not_there_is_an_exit_or_a_failed_start() {
    LocalSet::new()
        .run_until(async {
            let missing = std::env::temp_dir().join("kangentic-no-such-folder");
            match start_in(missing.to_str().unwrap(), Some("echo no")) {
                Err(failure) => assert_eq!(failure, StartFailure::NotStarted { code: 267 }),
                Ok(StartedTerminal { mut feed, .. }) => {
                    assert_eq!(std::env::consts::FAMILY, "unix");
                    assert_eq!(exit_of(&mut feed).await.code, 1);
                }
            }
        })
        .await;
}

/// Set in the program that has the test below play alone, because the limit is for the whole process.
#[cfg(target_os = "linux")]
const HAS_NO_FILES_LEFT: &str = "KANGENTIC_TEST_NO_FILES_LEFT";

#[cfg(target_os = "linux")]
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_system_without_a_terminal_left_says_so() {
    use std::io::Read;
    use std::process::{Command, Stdio};

    const NAME: &str = "real_terminals::a_system_without_a_terminal_left_says_so";
    if std::env::var_os(HAS_NO_FILES_LEFT).is_none() {
        let played = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", NAME, "--ignored"])
            .env(HAS_NO_FILES_LEFT, "1")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&played.stdout);
        assert!(
            played.status.success() && said.contains("1 passed"),
            "{said}"
        );
        return;
    }
    // The shell takes the limit back at the end, because this program could start nothing by then.
    let own = std::process::id();
    let line = format!(
        "prlimit --pid {own} --nofile=3:4096; echo set; read line; prlimit --pid {own} --nofile=1024:4096"
    );
    let mut limits = Command::new("sh")
        .args(["-c", &line])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut said = [0; 4];
    limits
        .stdout
        .as_mut()
        .unwrap()
        .read_exact(&mut said)
        .unwrap();
    let failure = start_in("/", Some("true")).err();
    drop(limits.stdin.take());
    assert!(limits.wait().unwrap().success());
    let Some(StartFailure::Refused(error)) = &failure else {
        panic!("it started, or it was not refused: {failure:?}");
    };
    assert_eq!(error.to_string(), "forkpty(3) failed.");
}

/// `fork` copies the page tables of the whole process, so a start costs more in a host with many terminals or much
/// memory. How much more depends on the computer: 400 MB held made one 28 ms on a small runner of GitHub. So the cost of
/// a bare `fork` of this process is measured at the same moment, and only what a start does beside it has a limit in
/// milliseconds. The numbers go past the test's captured output.
#[cfg(target_os = "linux")]
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_start_stays_quick_with_80_terminals_open() {
    use std::io::Write;
    use std::time::Instant;

    const OPEN: usize = 80;
    const TIMES: usize = 15;
    /// Milliseconds a start may take beyond two bare forks. A start has work beside its `fork`, which was a few
    /// milliseconds on a desktop computer with 400 MB held.
    const BESIDE: f64 = 25.0;

    fn since(from: Instant) -> f64 {
        from.elapsed().as_secs_f64() * 1000.0
    }

    /// A `fork` whose process ends at once: what the copy of this process costs here and now.
    fn bare_fork() -> f64 {
        let from = Instant::now();
        // SAFETY: the new process does nothing but end, see below.
        let pid = unsafe { libc::fork() };
        if pid == 0 {
            // SAFETY: it is safe after a `fork`, and runs nothing of this program.
            unsafe { libc::_exit(0) };
        }
        let took = since(from);
        assert!(pid > 0);
        // SAFETY: it takes numbers, and no status is asked for.
        let ended = unsafe { libc::waitpid(pid, std::ptr::null_mut(), 0) };
        assert_eq!(ended, pid);
        took
    }

    /// The fastest start, and the fastest of the bare forks between the starts. Taken in turns, both meet the same load
    /// and the same memory. The middles are printed, with that of the time until the shell's first text.
    async fn measure(what: &str) -> (f64, f64) {
        let mut forks = Vec::new();
        let mut calls = Vec::new();
        let mut firsts = Vec::new();
        for _ in 0..TIMES {
            forks.push(bare_fork());
            let from = Instant::now();
            let (terminal, mut feed) = start(Some("echo here"));
            calls.push(since(from));
            read_until(&mut feed, "here").await;
            firsts.push(since(from));
            exit_of(&mut feed).await;
            terminal.release();
        }
        forks.sort_by(f64::total_cmp);
        calls.sort_by(f64::total_cmp);
        firsts.sort_by(f64::total_cmp);
        let (fork, call, first) = (forks[TIMES / 2], calls[TIMES / 2], firsts[TIMES / 2]);
        let line = format!(
            "\nstart of a terminal, {what}: {call:.2} ms, its first text after {first:.2} ms, a bare fork {fork:.2} ms\n"
        );
        std::io::stderr().write_all(line.as_bytes()).unwrap();
        (calls[0], forks[0])
    }

    LocalSet::new()
        .run_until(async {
            measure("no other open").await;
            let mut open = Vec::new();
            for _ in 0..OPEN {
                open.push(start(Some("read line")));
            }
            let with_open = measure("80 open").await;
            // As much as a host holds with long scrollbacks. Each page is written, so that it is there.
            let held = vec![1_u8; 400_000_000];
            let grown = measure("80 open, and 400 MB held").await;
            assert_eq!(std::hint::black_box(&held).len(), 400_000_000);
            for (terminal, feed) in &mut open {
                terminal.write("\r").unwrap();
                exit_of(feed).await;
            }
            for (call, fork) in [with_open, grown] {
                assert!(
                    call < 2.0 * fork + BESIDE,
                    "a start took {call} ms, a bare fork {fork} ms"
                );
            }
        })
        .await;
}
