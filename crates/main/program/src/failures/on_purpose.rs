//! Lets a developer make a program of the app fail, to see what is reported of it.
//!
//! A program looks for the file `fail-now/<its name>` in the data folder. The file has one of [`WAYS`], and after a space
//! any text, which then is in the memory of the program that fails.
//!
//! Only a build with the tools for developers calls this, only while reports go to a stand-in, and only a program in the
//! test container or in the job of a preview does what the file says.

use std::fs;
use std::hint::black_box;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use kangentic_crash_reports::ProgramName;
use kangentic_run_guard::{PreviewJob, RunGuard, TestBox};

const LOOKS_EVERY: Duration = Duration::from_millis(250);

type Fails = fn(&str);

const WAYS: [(&str, Fails); 6] = [
    ("access", |_| read_nothing()),
    ("full-stack", |_| {
        black_box(fill_the_stack(1));
    }),
    ("abort", |_| std::process::abort()),
    ("exit", |_| std::process::exit(7)),
    ("panic", panics),
    ("a-thousand-panics", |text| {
        for _ in 0..1000 {
            panics(text);
        }
    }),
];

/// Looks for the file from now on.
pub fn listen(program: ProgramName, guard: &RunGuard) {
    let is_fenced = TestBox::here().is_ok() || PreviewJob::here(guard).is_ok();
    if !is_fenced {
        return;
    }
    let file = guard.data_dir().join("fail-now").join(program.name());
    let looking = thread::Builder::new()
        .name("fail-now".to_owned())
        .spawn(move || look(&file));
    if let Err(error) = looking {
        eprintln!("kangentic-app: this program will not fail when it is asked to: {error}");
    }
}

fn look(file: &PathBuf) {
    loop {
        thread::sleep(LOOKS_EVERY);
        let Ok(asked) = fs::read_to_string(file) else {
            continue;
        };
        // Else the program that is started again would fail too.
        if fs::remove_file(file).is_err() {
            continue;
        }
        let (way, text) = asked.trim().split_once(' ').unwrap_or((asked.trim(), ""));
        match WAYS.iter().find(|(name, _)| *name == way) {
            Some((_, fails)) => {
                fails(black_box(text));
                black_box(text);
            }
            None => eprintln!("kangentic-app: there is no way to fail called {way}"),
        }
    }
}

fn read_nothing() {
    let nowhere = black_box(std::ptr::without_provenance::<u64>(2048));
    // SAFETY: it is not. The system ends the program here, which is what was asked for.
    black_box(unsafe { nowhere.read_volatile() });
}

#[inline(never)]
#[expect(unconditional_recursion, reason = "that is what it is for")]
fn fill_the_stack(depth: u64) -> u64 {
    let room = black_box([depth; 64]);
    fill_the_stack(black_box(depth + 1)) + room[7]
}

/// On a thread of its own, so that the program goes on as it does after most panics.
#[expect(clippy::panic, reason = "that is what it is for")]
fn panics(text: &str) {
    let text = text.to_owned();
    let ended = thread::Builder::new()
        .name("fails".to_owned())
        .spawn(move || panic!("{text}"));
    if let Ok(thread) = ended {
        // The panic is what was asked for.
        let _ = thread.join();
    }
}
