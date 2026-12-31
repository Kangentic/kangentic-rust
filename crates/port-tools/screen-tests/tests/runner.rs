//! Plays the chosen files on a few workers, and writes a line for each file as soon as its last case is over.
//!
//! The lines are those of `scripts/port-spec/reporter.mjs`, so `port-spec.mjs` reads both kinds of tests alike.
use std::any::Any;
use std::cell::RefCell;
use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{Value, json};

#[path = "runner/proof.rs"]
mod proof;
pub use proof::prove;

use crate::counted::{take_counted, uncounted};
use crate::page::{Said, are_browsers_well, close_browsers, picture_as, take_said};
use crate::steps::{
    Failure, apart, attempt, from_script, has_tools, is_over, keep_failures, set_failing,
    start_limit,
};

// `CASE_TIME` is what a case may take, and what may be made for all cases of a file.
use crate::{CASE_TIME, FILES};

/// A name and its test. The names of a group stand before it: `The board > opens a card`.
pub type Case = (&'static str, fn());

/// One of those that a file makes from a list as it runs, such as one for each scene of the web demo.
pub struct MadeCase {
    name: String,
    test: Box<dyn Fn() + Send + Sync>,
}

impl MadeCase {
    pub fn new(name: impl Into<String>, test: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            name: name.into(),
            test: Box::new(test),
        }
    }
}

enum Cases {
    Named(&'static [Case]),
    Made(fn() -> Vec<MadeCase>),
}

enum Order {
    /// Any case on any worker.
    Free,
    /// A worker takes a stretch of the cases, because all it takes share something (see `shared`).
    Stretches,
    /// One after the other on one worker.
    OneByOne,
}

pub struct File {
    cases: Cases,
    order: Order,
    /// What a case may take.
    time: Duration,
    needs_tools: bool,
}

impl File {
    const fn new(cases: Cases, order: Order) -> Self {
        Self {
            cases,
            order,
            time: CASE_TIME,
            needs_tools: false,
        }
    }

    pub const fn free(cases: &'static [Case]) -> Self {
        Self::new(Cases::Named(cases), Order::Free)
    }

    /// The function makes the cases anew each time, and always the same ones.
    pub const fn made(cases: fn() -> Vec<MadeCase>) -> Self {
        Self::new(Cases::Made(cases), Order::Free)
    }

    /// Another time for each case of the file.
    pub const fn lasting(self, time: Duration) -> Self {
        Self { time, ..self }
    }

    /// Its cases ask for the tools for developers, so they are skipped on a program without them.
    pub const fn with_tools(self) -> Self {
        Self {
            needs_tools: true,
            ..self
        }
    }

    pub const fn sharing(cases: &'static [Case]) -> Self {
        Self::new(Cases::Named(cases), Order::Stretches)
    }

    pub const fn in_order(cases: &'static [Case]) -> Self {
        Self::new(Cases::Named(cases), Order::OneByOne)
    }

    fn cases(&self) -> Vec<MadeCase> {
        match self.cases {
            Cases::Named(cases) => cases
                .iter()
                .map(|&(name, test)| MadeCase::new(name, test))
                .collect(),
            Cases::Made(make) => make(),
        }
    }

    pub fn names(&self) -> Vec<String> {
        self.cases().into_iter().map(|case| case.name).collect()
    }
}

thread_local! {
    static SHARED: RefCell<Option<Rc<dyn Any>>> = const { RefCell::new(None) };
}

/// What the cases of a file have in common, such as a page with a project. Each worker makes it once, and again after a case
/// that failed, because nobody knows how that one left it. A file has one such thing.
#[track_caller]
pub fn shared<T: 'static>(make: fn() -> T) -> Rc<T> {
    if let Some(known) = SHARED.with_borrow(Clone::clone) {
        return known.downcast().expect("a file shares one kind of thing");
    }
    let made = Rc::new(uncounted(|| apart(CASE_TIME, make)));
    SHARED.set(Some(Rc::<T>::clone(&made)));
    made
}

/// Both kinds of mistake would let a test vanish without a word.
pub fn check_lists() -> usize {
    let mut count = 0;
    for (name, file) in FILES {
        let all = file.names();
        let names: HashSet<&String> = all.iter().collect();
        assert_eq!(names.len(), all.len(), "{name} has two cases of one name");
        assert!(!names.is_empty(), "{name} has no cases");
        count += names.len();
    }
    count
}

#[derive(Deserialize)]
struct Wanted {
    spec: String,
    /// What tells later that the file has changed since.
    text: Value,
}

pub struct Chosen {
    wanted: Wanted,
    file: &'static File,
    cases: Vec<MadeCase>,
}

impl Chosen {
    fn new(wanted: Wanted, file: &'static File) -> Self {
        Self {
            wanted,
            file,
            cases: file.cases(),
        }
    }

    /// How many cases a worker takes at once.
    fn stretch(&self, workers: usize) -> usize {
        match self.file.order {
            Order::Free => 1,
            Order::Stretches => self.cases.len().div_ceil(workers).max(1),
            Order::OneByOne => self.cases.len().max(1),
        }
    }
}

/// The name in the list for a file that the rig calls `ui/<name>.rs` or `e2e/<name>.rs`.
fn name_of(spec: &str) -> &str {
    let name = spec.split_once('/').map_or(spec, |(_, name)| name);
    name.trim_end_matches(".rs")
}

pub fn chosen() -> Vec<Chosen> {
    let list = fs::read_to_string(from_script("PORT_SPEC_FILES")).expect("the list is there");
    let list: Vec<Wanted> = serde_json::from_str(&list).expect("it is a list of files");
    list.into_iter()
        .map(|wanted| {
            let name = name_of(&wanted.spec);
            let known = FILES.iter().find(|(known, _)| *known == name);
            let (_, file) = known.unwrap_or_else(|| {
                panic!("{name} has no line in the list of all files, or the program is an old one")
            });
            Chosen::new(wanted, file)
        })
        .collect()
}

struct Stretch {
    file: usize,
    first: usize,
    count: usize,
}

struct Run<'a> {
    files: &'a [Chosen],
    output: PathBuf,
    /// The outcomes of each file, by the place of the case.
    outcomes: Mutex<Vec<Vec<Value>>>,
    drawn: Mutex<HashSet<String>>,
    done: AtomicUsize,
}

/// Says whether all passed.
pub fn play(files: &[Chosen]) -> bool {
    let workers = from_script("PORT_SPEC_WORKERS")
        .parse::<usize>()
        .unwrap_or(1)
        .clamp(1, 3);
    let output = PathBuf::from(from_script("PORT_SPEC_OUTPUT"));
    play_in(files, output, workers)
}

/// The same, with the folder for the results and the number of workers given.
fn play_in(files: &[Chosen], output: PathBuf, workers: usize) -> bool {
    let run = Run {
        files,
        output,
        outcomes: Mutex::new(
            files
                .iter()
                .map(|chosen| vec![Value::Null; chosen.cases.len()])
                .collect(),
        ),
        drawn: Mutex::default(),
        done: AtomicUsize::new(0),
    };
    // Those of the last run would be taken for those of this one.
    let _ = fs::remove_dir_all(run.output.join("failures"));
    fs::create_dir_all(&run.output).expect("a folder for the results");
    let mut stretches = Vec::new();
    for (file, chosen) in files.iter().enumerate() {
        let size = chosen.stretch(workers);
        for first in (0..chosen.cases.len()).step_by(size) {
            let count = size.min(chosen.cases.len() - first);
            stretches.push(Stretch { file, first, count });
        }
    }
    keep_failures();
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..workers.min(stretches.len()) {
            scope.spawn(|| {
                while let Some(stretch) = stretches.get(next.fetch_add(1, Ordering::Relaxed)) {
                    for place in stretch.first..stretch.first + stretch.count {
                        run.play_case(stretch.file, place);
                    }
                    SHARED.take();
                }
                close_browsers();
            });
        }
    });
    let outcomes = run
        .outcomes
        .into_inner()
        .unwrap_or_else(PoisonError::into_inner);
    outcomes
        .iter()
        .flatten()
        .all(|outcome| outcome["status"] == "passed" || outcome["status"] == "skipped")
}

impl Run<'_> {
    fn play_case(&self, file: usize, place: usize) {
        let Chosen {
            wanted,
            file: how,
            cases,
        } = &self.files[file];
        let MadeCase { name, test } = &cases[place];
        if how.needs_tools && !has_tools() {
            let outcome = json!({ "name": name, "status": "skipped", "ms": 0, "errors": [] });
            return self.keep(file, place, outcome);
        }
        let spec = name_of(&wanted.spec);
        let kept = self
            .output
            .join("failures")
            .join(format!("{spec}-{}", place + 1));
        if let Some(folder) = kept.parent() {
            let _ = fs::create_dir_all(folder);
        }
        picture_as(kept.display().to_string());
        // What a page said before belongs to no case.
        take_said();
        take_counted();
        let start = Instant::now();
        start_limit(Some(how.time));
        let mut ended = attempt(|| {
            test();
            // Not every step looks at the time, such as one that only reads.
            std::assert!(!is_over(), "it did all it should, but its time was over");
        });
        start_limit(None);
        let took = start.elapsed().as_millis();
        let counted = take_counted();
        if let Err(failure) = &mut ended {
            set_failing(true);
            SHARED.take();
            set_failing(false);
            if !are_browsers_well() {
                failure.message = format!("the browser ended by itself: {}", failure.message);
            }
        }
        let Said {
            notes,
            console,
            page_errors,
            drawn,
            ..
        } = take_said();
        self.keep_drawn(drawn);
        let outcome = json!({
            "name": name,
            "status": if ended.is_ok() { "passed" } else { "failed" },
            "ms": u64::try_from(took).unwrap_or(u64::MAX),
            "errors": ended.as_ref().err().map(Failure::text).into_iter().collect::<Vec<_>>(),
            "notes": notes,
            "console": console,
            "pageErrors": page_errors,
            "counted": counted,
        });
        if ended.is_err() {
            let words = serde_json::to_string_pretty(&outcome).unwrap_or_default();
            let _ = fs::write(kept.with_extension("json"), words);
        }
        self.keep(file, place, outcome);
    }

    /// Adds the ids that a page drew to one list for the whole run.
    fn keep_drawn(&self, ids: Vec<String>) {
        let mut known = self.drawn.lock().unwrap_or_else(PoisonError::into_inner);
        let new: Vec<String> = ids
            .into_iter()
            .filter(|id| known.insert(id.clone()))
            .collect();
        if !new.is_empty() {
            append(&self.output.join("drawn.txt"), &new.join("\n"));
        }
    }

    fn keep(&self, file: usize, place: usize, outcome: Value) {
        let mut outcomes = self.outcomes.lock().unwrap_or_else(PoisonError::into_inner);
        let cases = &mut outcomes[file];
        cases[place] = outcome;
        if cases.iter().any(Value::is_null) {
            return;
        }
        let Wanted { spec, text } = &self.files[file].wanted;
        let line = json!({ "spec": spec, "text": text, "cases": cases }).to_string();
        append(&self.output.join("cases.jsonl"), &line);
        let passed = cases.iter().filter(|one| one["status"] == "passed").count();
        let done = self.done.fetch_add(1, Ordering::Relaxed) + 1;
        println!(
            "{done}/{} {spec}: {passed} of {} passed",
            self.files.len(),
            cases.len()
        );
    }
}

fn append(file: &PathBuf, line: &str) {
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(file)
        .expect("the results open");
    writeln!(file, "{line}").expect("a line is written");
}
