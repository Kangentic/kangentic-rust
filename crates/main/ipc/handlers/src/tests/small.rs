//! `fixtures/record/small.ts`

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_config::config::Values as Settings;
use kangentic_error_reporting::refusal::RefusalError;
use kangentic_i18n::Locale;
use kangentic_ipc_task_lifecycle::app::TaskLocks;
use kangentic_port_fixtures::Case;
use kangentic_shared_domain::i18n::SHIPPED_LOCALES;
use kangentic_shared_types::AppConfig;
use serde_json::{Map, Value, json};
use tokio::sync::oneshot;

use super::bench::{Answer, Bench, Values, replay};
use super::cases;
use super::world::{FakeApp, World};
use crate::app::{Failure, MainWindow};
use crate::i18n::{read_language_info, save_language_for_restart};
use crate::main_thread::MainThread;
use crate::register_all::send_to_renderer::{PushLog, Renderer, send_to_renderer};
use crate::tasks::strategy_propagation::resync_sessions;
use crate::tasks::task_lifecycle_lock::TaskLifecycleLocks;
use kangentic_port_fixtures::Log;

impl Renderer for FakeApp {
    fn is_destroyed(&self) -> bool {
        MainWindow::is_destroyed(self)
    }

    fn send(&self, channel: &str, values: &[Value]) -> Result<(), Failure> {
        let sent = std::iter::once(json!(channel)).chain(values.iter().cloned());
        self.ask("send", sent.collect()).map(drop)
    }
}

impl PushLog for FakeApp {
    fn record(&self, channel: &str, values: Vec<Value>, is_dropped: bool) {
        self.bench
            .log(json!(["record-push", channel, values, is_dropped]));
    }
}

struct App {
    fake: Rc<FakeApp>,
    locks: TaskLifecycleLocks,
}

pub(super) fn wait(bench: &Bench, milliseconds: u64) -> oneshot::Receiver<()> {
    let (over, wait) = oneshot::channel();
    bench
        .timers
        .after(Duration::from_millis(milliseconds), move || {
            let _ = over.send(());
        });
    wait
}

fn call(app: &App, method: &str, values: &Values<'_>) -> Answer {
    let bench = app.fake.bench.clone();
    match method {
        "lock" => {
            let (task_id, name) = (values.text(0), values.text(1));
            let (milliseconds, error): (u64, Option<String>) = (values.get(2), values.get(3));
            let place = TaskLocks::lock(&app.locks, &task_id);
            let asked = name.clone();
            let log = bench.clone();
            let mut work: LocalBoxFuture<'static, Result<Value, Failure>> = Box::pin(async move {
                let _held = place.await;
                log.log(json!(["starts", name]));
                if milliseconds > 0 {
                    wait(&log, milliseconds).await?;
                }
                log.log(json!(["ends", name]));
                match error {
                    Some(error) => Err(Failure::from(error)),
                    None => Ok(json!(name)),
                }
            });
            // As with a call of an `async` function, what comes before the first wait happens now.
            let first = (&mut work).now_or_never();
            bench.log(json!(["asked", asked]));
            match first {
                Some(result) => Answer::later(std::future::ready(result)),
                None => Answer::Later(work),
            }
        }
        "lock-twice" => {
            for name in ["one", "two"] {
                let place = app.locks.place(&values.text(0));
                let log = bench.clone();
                let milliseconds = values.get(1);
                crate::detach(&*bench, async move {
                    let _held = place.await;
                    log.log(json!(["starts", name]));
                    let _ = wait(&log, milliseconds).await;
                    log.log(json!(["ends", name]));
                });
            }
            bench.log(json!(["asked"]));
            Answer::Nothing
        }
        "held" => Answer::Now(Ok(json!(app.locks.held_count()))),
        _ => unreachable!("{method}"),
    }
}

fn app(bench: &Rc<Bench>, world: World) -> App {
    App {
        fake: FakeApp::new(bench, world),
        locks: TaskLifecycleLocks::default(),
    }
}

#[test]
fn a_task_is_locked_in_the_order_of_the_calls() {
    replay("task-locks", app, call);
}

#[test]
fn one_who_leaves_the_line_gives_the_place_up() {
    let locks = TaskLifecycleLocks::default();
    let first = locks.place("t");
    let leaves_early = locks.place("t");
    let leaves_late = locks.place("t");
    let last = locks.place("t");
    drop(leaves_early);
    // The one behind has it now, and leaves without having looked.
    drop(first);
    drop(leaves_late);
    let held = last.now_or_never();
    assert!(held.is_some());
    assert_eq!(locks.held_count(), 1);
    drop(held);
    assert_eq!(locks.held_count(), 0);
}

#[test]
fn a_window_is_told_and_the_log_says_so() {
    for case in cases("sent-to-windows") {
        let bench = Bench::new();
        let fake = FakeApp::new(&bench, case.argument(0));
        let calls: Vec<Vec<Value>> = case.argument(1);
        let recorded: Vec<Vec<Value>> = calls
            .iter()
            .enumerate()
            .map(|(index, step)| {
                let sent = send_to_renderer(
                    &*fake,
                    &*fake,
                    step[1].as_str().unwrap(),
                    step[2..].to_vec(),
                );
                let mut events = bench.events();
                events.extend(
                    sent.err()
                        .map(|error| json!(["threw", index, error.to_string()])),
                );
                events
            })
            .collect();
        case.assert_returns(&recorded);
    }
}

fn locales(case: &Case, index: usize) -> Vec<Locale> {
    let given = case.raw_argument(index).is_some();
    if given {
        case.argument(index)
    } else {
        SHIPPED_LOCALES.to_vec()
    }
}

#[test]
fn a_language_is_suggested() {
    for case in cases("language-info") {
        let mut config = AppConfig::default();
        let changes: Map<String, Value> = case.argument(1);
        config.display_language =
            serde_json::from_value(changes.get("displayLanguage").cloned().unwrap_or_default())
                .unwrap();
        config.has_answered_language_suggestion =
            changes.contains_key("hasAnsweredLanguageSuggestion");
        let info = read_language_info(
            case.argument(0),
            &config,
            &case.argument::<Vec<String>>(2),
            &locales(&case, 3),
        );
        case.assert_returns(&info);
    }
}

#[test]
fn a_language_is_saved_for_the_restart() {
    for case in cases("language-saves") {
        let mut saved = Vec::new();
        let is_saved: bool = case.argument(1);
        // A missing value is written as an object of the recorder's own.
        let locale = case
            .raw_argument(0)
            .filter(|locale| locale.get("$js").is_none());
        let answer = save_language_for_restart(
            |changes: &Settings| {
                saved.push(changes.clone());
                is_saved
            },
            locale,
            &locales(&case, 2),
        );
        case.assert_returns(&match answer {
            Ok(locale) => json!({ "answer": locale.code(), "saved": saved }),
            Err(error) => {
                let is_refusal = error.is::<RefusalError>();
                let name = if is_refusal { "RefusalError" } else { "Error" };
                json!({ "threw": error.to_string(), "name": name, "saved": saved })
            }
        });
    }
}

struct Counter(Cell<u32>);

#[test]
fn another_thread_reaches_the_app_on_its_own() {
    fn add(counter: &Rc<Counter>) -> u32 {
        counter.0.set(counter.0.get() + 1);
        counter.0.get()
    }
    fn from_another_thread(bench: &Bench, main: MainThread<Counter>) -> u32 {
        let asked = std::thread::spawn(move || {
            main.tell(|counter| {
                add(counter);
            });
            main.ask(0, add)
        });
        while !asked.is_finished() {
            bench.settle();
            std::thread::yield_now();
        }
        asked.join().unwrap()
    }
    let bench = Bench::new();
    let counter = Rc::new(Counter(Cell::new(1)));
    let main = MainThread::of(&counter, &*bench);
    assert_eq!(
        main.ask(0, add),
        2,
        "on the thread of the app it is asked directly"
    );
    assert_eq!(from_another_thread(&bench, main.clone()), 4);
    drop(counter);
    assert_eq!(
        from_another_thread(&bench, main),
        0,
        "an app that is gone answers nothing"
    );
}

#[test]
fn a_note_in_turn_comes_after_what_another_thread_told_before() {
    let bench = Bench::new();
    let notes = Rc::new(RefCell::new(Vec::new()));
    let main = MainThread::of(&notes, &*bench);
    let other = main.clone();
    std::thread::spawn(move || other.tell(|notes| notes.borrow_mut().push("another thread")))
        .join()
        .unwrap();
    main.tell_in_turn(|notes| notes.borrow_mut().push("in turn"));
    main.tell(|notes| notes.borrow_mut().push("at once"));
    bench.settle();
    assert_eq!(*notes.borrow(), ["at once", "another thread", "in turn"]);
}

/// A board that was not told shows the sessions as they were, so the log says why.
#[test]
fn a_board_that_cannot_be_told_to_read_its_sessions_again_is_in_the_log() {
    struct PageGone;

    impl Renderer for PageGone {
        fn is_destroyed(&self) -> bool {
            false
        }

        fn send(&self, _: &str, _: &[Value]) -> Result<(), Failure> {
            Err("the page is gone".into())
        }
    }

    let log = Log::listen();
    resync_sessions(&PageGone, "p");
    log.assert_says(
        &[
            "ERROR",
            "The board could not be told to read its sessions again",
            "the page is gone",
        ],
        &[],
    );
}
