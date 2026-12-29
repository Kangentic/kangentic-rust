//! A program that crashes in the way it is asked to, for the tests.
//!
//! `crash <data folder> <way>` where a way is one of [`WAYS`]. It crashes only in the test container, or inside the job of the preview that has
//! this data folder. `crash <data folder> well <milliseconds>` sleeps, to see what the catcher costs.

#![expect(clippy::panic, reason = "that is what it is for")]

use std::env;
use std::ffi::{OsStr, OsString};
use std::hint::black_box;
use std::path::PathBuf;
use std::process::ExitCode;
use std::thread;
use std::time::{Duration, Instant};

use kangentic_crash_reports::{Build, Catcher, HELPER, Hook, ProgramName, Spool, become_helper};
use kangentic_run_guard::{PreviewJob, RunGuard, TestBox};

/// Something of the user, on the stack and in registers at the time of the crash. The tests look for it in what was kept.
const OF_THE_USER: &[u8; 32] = b"marker-title-of-a-secret-project";

const WAYS: [(&str, fn()); 9] = [
    ("access", read_nothing),
    ("full-stack", || {
        black_box(fill_the_stack(black_box(1)));
    }),
    ("no-memory", ask_for_too_much),
    ("abort", || std::process::abort()),
    ("c-library", crash_in_c),
    ("panic", || {
        panic!("{}", String::from_utf8_lossy(OF_THE_USER))
    }),
    ("panic-in-panic", panic_twice),
    ("panic-on-a-thread", panic_and_go_on),
    ("a-thousand-panics", || {
        (0..1000).for_each(|_| panic_and_go_on())
    }),
];

fn main() -> ExitCode {
    let started = Instant::now();
    let mut arguments = env::args_os().skip(1).peekable();
    if arguments.next_if(|word| word == HELPER).is_some() {
        return match become_helper(arguments) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        };
    }
    let asked: Option<(PathBuf, OsString)> =
        arguments.next().map(PathBuf::from).zip(arguments.next());
    let Some((data_dir, way)) = asked else {
        eprintln!("crash <data folder> <way>");
        return ExitCode::FAILURE;
    };
    let spool = Spool::in_data_folder(&data_dir);
    let build = Build {
        version: "0.74.0".to_owned(),
        commit: Some("abc".to_owned()),
    };
    let hook = Hook::install(ProgramName::SearchWorker, build.clone(), spool.clone());
    let own = env::current_exe().unwrap_or_default();
    let catcher = Catcher::start(own, ProgramName::SearchWorker, &build, &spool);
    if let Err(error) = &catcher {
        eprintln!("{error}");
    }
    println!("ready after {} us", started.elapsed().as_micros());
    if way == "well" {
        let time = arguments
            .next()
            .and_then(|time| time.to_str()?.parse().ok());
        thread::sleep(Duration::from_millis(time.unwrap_or(0)));
        return ExitCode::SUCCESS;
    }
    let is_fenced = TestBox::here().is_ok()
        || RunGuard::new(&data_dir).is_ok_and(|guard| PreviewJob::here(&guard).is_ok());
    let found = WAYS.iter().find(|(name, _)| OsStr::new(name) == way);
    let Some((_, crash)) = found.filter(|_| is_fenced) else {
        eprintln!("there is no such way, or this is neither the test container nor a preview");
        return ExitCode::FAILURE;
    };
    with_a_marker(*crash);
    hook.end();
    println!("went on");
    ExitCode::SUCCESS
}

/// Runs it below a frame that has the user's text in it, and a variable that has it too.
#[inline(never)]
fn with_a_marker(crash: fn()) {
    let text = black_box(*OF_THE_USER);
    let words: [u64; 4] = std::array::from_fn(|at| {
        let word = text[at * 8..]
            .first_chunk::<8>()
            .copied()
            .unwrap_or_default();
        u64::from_le_bytes(word)
    });
    black_box(&words);
    crash();
    black_box((&text, &words));
}

fn read_nothing() {
    let nowhere = black_box(std::ptr::without_provenance::<u64>(2048));
    // SAFETY: it is not. The system ends the program here, which is what was asked for.
    let read = unsafe { nowhere.read_volatile() };
    black_box(read);
}

#[inline(never)]
#[expect(unconditional_recursion, reason = "that is what it is for")]
fn fill_the_stack(depth: u64) -> u64 {
    let room = black_box([depth; 64]);
    fill_the_stack(black_box(depth + 1)) + room[7]
}

fn ask_for_too_much() {
    let much = black_box(isize::MAX as usize - 4096);
    black_box(vec![1_u8; much]);
}

fn crash_in_c() {
    // SAFETY: it is not. The function reads from an address that nothing is at.
    let length = unsafe { strlen(black_box(std::ptr::without_provenance(2048))) };
    black_box(length);
}

unsafe extern "C" {
    fn strlen(text: *const std::ffi::c_char) -> usize;
}

struct PanicsAtTheEnd;

impl Drop for PanicsAtTheEnd {
    fn drop(&mut self) {
        panic!("a second one");
    }
}

fn panic_twice() {
    let _second = PanicsAtTheEnd;
    panic!("the first one");
}

fn panic_and_go_on() {
    let ended = thread::Builder::new().name("search".to_owned()).spawn(|| {
        panic!("{}", String::from_utf8_lossy(OF_THE_USER));
    });
    // Its panic is the answer.
    let _ = ended.map(thread::JoinHandle::join);
}
