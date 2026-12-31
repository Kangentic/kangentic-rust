//! The time a case has, and what a failure leaves.
//!
//! A case runs on one thread of its own, so the time and the failure are kept with the thread.
use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, Location, catch_unwind, resume_unwind};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Where no case runs: a browser that starts or ends.
pub const OUTSIDE: Duration = Duration::from_secs(30);

thread_local! {
    static LIMIT: Cell<Option<Limit>> = const { Cell::new(None) };
    static FAILURE: RefCell<Option<Failure>> = const { RefCell::new(None) };
    static IS_FAILING: Cell<bool> = const { Cell::new(false) };
}

#[derive(Clone, Copy)]
struct Limit {
    start: Instant,
    time: Duration,
}

/// What a case said as it ended, and the line it was at.
#[derive(Clone, Debug)]
pub struct Failure {
    pub message: String,
    pub at: String,
}

impl Failure {
    /// The form that `scripts/port-spec/causes.mjs` reads.
    pub fn text(&self) -> String {
        format!("{}\n{}", self.message, self.at)
    }
}

/// A variable that the script sets which starts the program: `scripts/port-spec.mjs`, or `demo/tests.mjs` for the web demo.
pub fn from_script(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| {
        panic!("{name} is missing. Start this through scripts/port-spec.mjs or demo/tests.mjs.")
    })
}

/// Whether the program that is played has the tools for developers. `--devtools` of the script asks for them.
pub fn has_tools() -> bool {
    std::env::var("PORT_SPEC_TOOLS").is_ok_and(|tools| !tools.is_empty())
}

/// The folder of the repository. The program can come from another computer, so it is no path of the build.
pub fn root() -> &'static Path {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| PathBuf::from(from_script("PORT_SPEC_ROOT")))
}

/// Keeps the words and the line of each panic for the case that runs. One where no case runs is printed, because nobody would ask for it.
pub fn keep_failures() {
    std::panic::set_hook(Box::new(|info| {
        let words = info.payload();
        let message = words
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| words.downcast_ref::<&str>().map(ToString::to_string))
            .unwrap_or_else(|| "it ended without a word".to_owned());
        let at = info.location().map(line_of).unwrap_or_default();
        // A thread that ends has no place for it any more.
        let kept = FAILURE.try_with(|failure| {
            failure.replace(Some(Failure {
                message: message.clone(),
                at: at.clone(),
            }))
        });
        let is_in_a_case = LIMIT.try_with(Cell::get).is_ok_and(|limit| limit.is_some());
        if kept.is_err() || !is_in_a_case {
            eprintln!("{message}\n{at}");
        }
    }));
}

/// The line of a test, such as `at toast.rs:12: toast.click();`.
fn line_of(place: &Location) -> String {
    let file = place.file().replace('\\', "/");
    let text = std::env::var("PORT_SPEC_ROOT")
        .ok()
        .and_then(|root| std::fs::read_to_string(Path::new(&root).join(&file)).ok())
        .unwrap_or_default();
    let line = text
        .lines()
        .nth(place.line() as usize - 1)
        .unwrap_or_default()
        .trim();
    format!(
        "at {}:{}: {line}",
        file.rsplit('/').next().unwrap_or(&file),
        place.line()
    )
}

/// Runs a part of a case, and gives back why it failed.
pub fn attempt<T>(part: impl FnOnce() -> T) -> Result<T, Failure> {
    catch_unwind(AssertUnwindSafe(part)).map_err(|_| {
        FAILURE.take().unwrap_or(Failure {
            message: "it ended without a word".into(),
            at: String::new(),
        })
    })
}

/// Runs `part`, and `last` after it however it ended.
pub fn and_then_always<T>(part: impl FnOnce() -> T, last: impl FnOnce()) -> T {
    let ended = catch_unwind(AssertUnwindSafe(part));
    let first = FAILURE.take();
    let cleaned = catch_unwind(AssertUnwindSafe(last));
    match ended {
        Ok(value) => {
            if let Err(panic) = cleaned {
                resume_unwind(panic);
            }
            value
        }
        Err(panic) => {
            FAILURE.set(first);
            resume_unwind(panic)
        }
    }
}

/// Whether a page that closes now belongs to a case that failed.
pub fn is_failing() -> bool {
    std::thread::panicking() || IS_FAILING.get()
}

pub fn set_failing(is_failing: bool) {
    IS_FAILING.set(is_failing);
}

/// Gives the case this time from now on, or none when it is over.
pub fn start_limit(time: Option<Duration>) {
    LIMIT.set(time.map(|time| Limit {
        start: Instant::now(),
        time,
    }));
}

/// Runs a part with a time of its own, which the case that goes on after it does not pay. What failed before stays the failure
/// that is told.
pub fn apart<T>(time: Duration, part: impl FnOnce() -> T) -> T {
    let limit = LIMIT.get();
    let failure = FAILURE.take();
    let start = Instant::now();
    start_limit(Some(time));
    let value = part();
    LIMIT.set(limit.map(|limit| Limit {
        start: limit.start + start.elapsed(),
        ..limit
    }));
    FAILURE.set(failure);
    value
}

/// Another time for the case that runs, counted from its start.
pub fn set_timeout(milliseconds: u64) {
    if let Some(limit) = LIMIT.get() {
        LIMIT.set(Some(Limit {
            time: Duration::from_millis(milliseconds),
            ..limit
        }));
    }
}

/// What the case has left.
pub fn left() -> Duration {
    LIMIT.get().map_or(OUTSIDE, |limit| {
        limit.time.saturating_sub(limit.start.elapsed())
    })
}

pub fn is_over() -> bool {
    left().is_zero()
}

/// What a step that asks for `wanted` milliseconds may take.
pub fn step_limit(wanted: Option<u64>) -> Duration {
    let left = answer_limit();
    let wanted = wanted.or_else(quick_step).map(Duration::from_millis);
    wanted.map_or(left, |wanted| wanted.clamp(Duration::from_millis(1), left))
}

/// What the page may take to answer a function. `--quick` does not shorten it, as Playwright gives this no time of its own either.
pub fn answer_limit() -> Duration {
    left().max(Duration::from_millis(1))
}

/// `--quick`: a step without a time of its own waits 5 seconds and not for the whole case.
fn quick_step() -> Option<u64> {
    std::env::var_os("PORT_SPEC_QUICK").map(|_| 5_000)
}

/// The answer of a step that must not fail. `what` is the step it was.
#[track_caller]
pub fn must<T, E: std::fmt::Display>(what: &str, answer: Result<T, E>) -> T {
    match answer {
        Ok(answer) => answer,
        Err(error) => panic!("{what}: {error}"),
    }
}

/// Stands still. A test waits for what it looks for. This is for the few that look at what happens in a stretch of time.
#[track_caller]
pub fn pause(milliseconds: u64) {
    let time = Duration::from_millis(milliseconds);
    assert!(time < left(), "the time of the test was over");
    std::thread::sleep(time);
}

/// How far the date of a page is from that of the computer, in milliseconds. The web demo sets a date of its own, so there it is nothing.
pub fn date_shift() -> Option<i64> {
    let shift = from_script("PORT_SPEC_DATE_SHIFT");
    (shift != "none").then(|| shift.parse().expect("a number of milliseconds"))
}

/// The date of the page in milliseconds. It is not that of the computer.
pub fn page_now() -> i64 {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("the clock is right");
    i64::try_from(now.as_millis()).expect("it is not that late") + date_shift().unwrap_or_default()
}
