//! Stands in for a program that the measured app starts, and notes when it ran: `scripts/port-actions/launch.mjs`.
//!
//! One program under several names, compiled with `rustc` alone. By the name it is called with it is
//!
//! * `claude`: the agent. It draws its mark at once, and again for each new size, as an agent does: both programs wait up to
//!   400 ms for that. It waits as an agent does that is still starting, and then becomes the mock agent of
//!   `scripts/port-bench`. What the app adds to a start is then not hidden behind the start of Node.
//! * `bash` without a command: a shell. It draws its mark, reads a line, and lets the real shell run it.
//! * anything else, such as `git` or the `sleep` of a setup script: it runs the real program of that name, and notes when that began and ended.
//!
//! `calls.log` beside it gets one line of JSON for each event. `agent.conf` beside it names Node and the mock agent.
//! For the test container, so for Linux.
use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, Write};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, exit};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// What a program below another stand-in finds. Git starts git, and only the outer one is the app's.
const INSIDE: &str = "PORT_STAND_IN_INSIDE";
/// `MARKS` in `launch-page.mjs` has the same colors.
const SHELL_MARK: &str = "\x1b[48;2;0;90;255m        \x1b[0m";
/// bash, zsh and fish ask that pasted text is marked while their line editor reads, and take it back before a line runs.
const READS: &str = "\x1b[?2004h";
const READS_NO_MORE: &str = "\x1b[?2004l";
/// The agent's whole screen: the alternate one, no cursor, cleared, and its mark on two lines.
const AGENT_FRAME: &str = "\x1b[?1049h\x1b[?25l\x1b[2J\x1b[1;1H\x1b[48;2;255;140;0m        \x1b[0m\x1b[2;1H\x1b[48;2;255;140;0m        \x1b[0m";
/// Long enough that a terminal which comes on the screen late still shows the mark, before the mock agent draws over it.
const AGENT_STARTS_FOR: Duration = Duration::from_millis(2500);
const SIGINT: i32 = 2;
const SIGWINCH: i32 = 28;

unsafe extern "C" {
    fn signal(number: i32, handler: extern "C" fn(i32)) -> usize;
    fn write(file: i32, data: *const u8, length: usize) -> isize;
}

extern "C" fn stay(_number: i32) {}

extern "C" fn draw_again(_number: i32) {
    // SAFETY: a signal handler may call `write`, and the text lives as long as the program.
    unsafe { write(1, AGENT_FRAME.as_ptr(), AGENT_FRAME.len()) };
}

struct Log {
    file: PathBuf,
    program: String,
    arguments: Vec<String>,
}

impl Log {
    fn note(&self, event: &str) {
        if env::var_os(INSIDE).is_some() {
            return;
        }
        let at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |time| time.as_secs_f64() * 1000.0);
        let folder = env::current_dir().map_or(String::new(), |folder| folder.display().to_string());
        let arguments: Vec<String> = self.arguments.iter().map(|argument| quoted(argument)).collect();
        let line = format!(
            "{{\"at\":{at:.3},\"event\":{},\"program\":{},\"pid\":{},\"cwd\":{},\"args\":[{}]}}\n",
            quoted(event), quoted(&self.program), std::process::id(), quoted(&folder), arguments.join(","),
        );
        // One write to the end of the file, so lines of two programs never mix.
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&self.file) {
            let _ = file.write_all(line.as_bytes());
        }
    }
}

fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for letter in text.chars().take(300) {
        match letter {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            letter if (letter as u32) < 0x20 => out.push(' '),
            letter => out.push(letter),
        }
    }
    out.push('"');
    out
}

fn say(text: &str) {
    let mut out = io::stdout();
    let _ = out.write_all(text.as_bytes());
    let _ = out.flush();
}

/// The program of this name that the rest of the path has.
fn real(name: &str, own_folder: &Path) -> PathBuf {
    let path = env::var_os("PATH").unwrap_or_default();
    env::split_paths(&path)
        .filter(|folder| folder != own_folder)
        .map(|folder| folder.join(name))
        .find(|file| file.is_file())
        .unwrap_or_else(|| {
            eprintln!("stand-in: there is no other {name}");
            exit(127);
        })
}

fn code_of(status: ExitStatus) -> i32 {
    status.code().unwrap_or_else(|| 128 + status.signal().unwrap_or(0))
}

/// A run with a command is one that nobody types into: `-c`, `-lc`, `-ilc`.
fn has_command(arguments: &[String]) -> bool {
    arguments.iter().any(|argument| argument.starts_with('-') && !argument.starts_with("--") && argument.ends_with('c'))
}

fn hand_over(log: &Log, program: &Path) -> ! {
    log.note("start");
    let status = Command::new(program).args(env::args_os().skip(1)).env(INSIDE, "1").status();
    log.note("end");
    match status {
        Ok(status) => exit(code_of(status)),
        Err(error) => {
            eprintln!("stand-in: {error}");
            exit(126);
        }
    }
}

fn shell(log: &Log, program: &Path) {
    log.note("start");
    // Ctrl+C is for what runs in the shell. A handler, because a program would inherit that it is ignored.
    // SAFETY: the handler does nothing, so it may run at any time.
    unsafe { signal(SIGINT, stay) };
    say(&format!("{SHELL_MARK}\r\n{SHELL_MARK}\r\n{READS}$ "));
    log.note("drew");
    let mut lines = io::stdin().lock().lines();
    while let Some(Ok(line)) = lines.next() {
        log.note("line");
        say(READS_NO_MORE);
        let line = line.trim();
        if line == "exit" {
            break;
        }
        if !line.is_empty() {
            let _ = Command::new(program).args(["--norc", "--noprofile", "-c", line]).status();
        }
        say(&format!("{READS}$ "));
    }
    log.note("end");
}

fn agent(log: &Log, folder: &Path) -> io::Error {
    let arguments: Vec<_> = env::args_os().skip(1).collect();
    let asks_only = log.arguments.iter().any(|argument| ["--version", "--help", "-h", "-p", "--print"].contains(&argument.as_str()));
    log.note("start");
    if !asks_only {
        // SAFETY: the handler only writes. Starting the mock agent takes it away again.
        unsafe { signal(SIGWINCH, draw_again) };
        say(AGENT_FRAME);
        log.note("drew");
        thread::sleep(AGENT_STARTS_FOR);
    }
    let conf = fs::read_to_string(folder.join("agent.conf")).unwrap_or_default();
    let mut lines = conf.lines();
    let (node, mock) = (lines.next().unwrap_or("node"), lines.next().unwrap_or_default());
    if asks_only {
        let status = Command::new(node).arg(mock).args(&arguments).status();
        log.note("end");
        exit(status.map_or(126, code_of));
    }
    Command::new(node).arg(mock).args(&arguments).exec()
}

fn main() {
    let own = env::current_exe().unwrap_or_default();
    let folder = own.parent().map(Path::to_path_buf).unwrap_or_default();
    let name = own.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let arguments: Vec<String> = env::args_os().skip(1).map(|argument| argument.to_string_lossy().into_owned()).collect();
    let log = Log { file: folder.join("calls.log"), program: name.clone(), arguments };
    if name == "claude" {
        eprintln!("stand-in: {}", agent(&log, &folder));
        exit(126);
    }
    let program = real(&name, &folder);
    if name == "bash" && !has_command(&log.arguments) && env::var_os(INSIDE).is_none() {
        shell(&log, &program);
    } else {
        hand_over(&log, &program);
    }
}
