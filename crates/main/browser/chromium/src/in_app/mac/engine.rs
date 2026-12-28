//! Chromium in the app: how it starts at the first pane, gets its turns, rests with no pane, and ends with the app.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use kangentic_browser_pane::{PaneError, WindowThread};
use objc2::MainThreadMarker;
use objc2::rc::autoreleasepool;

use super::{application, timer};
use crate::app_side::{Helper, Launcher, Said};
use crate::helper::in_app as chromium;
use crate::in_app::bundle::Bundle;
use crate::in_app::life::{Inbox, Life, Run, Start, refusals};
use crate::in_app::pump::Pump;
use crate::in_app::turns::{InTurns, Turns};
use crate::link::ToHelper;

/// How long the end of the app waits for the pages.
const END_LIMIT: Duration = Duration::from_secs(2);
/// Turns after that. Chromium's own example gives as many, because what a closed page leaves behind ends in them.
const LAST_TURNS: u32 = 10;

static LIFE: Mutex<Life> = Mutex::new(Life::new());
static PUMP: LazyLock<Mutex<Pump>> = LazyLock::new(Mutex::default);
static TURNS: LazyLock<Arc<Turns>> = LazyLock::new(Arc::default);
type Early = Inbox<(ToHelper, Vec<u8>)>;

/// What the app says while Chromium starts.
static INBOX: LazyLock<Mutex<Early>> = LazyLock::new(Mutex::default);

thread_local! {
    /// The start of Chromium, which waits for a turn.
    static FIRST: RefCell<Option<First>> = const { RefCell::new(None) };
    static LATER: RefCell<Vec<Box<dyn FnOnce()>>> = const { RefCell::new(Vec::new()) };
}

struct First {
    parts: Bundle,
    data_dir: PathBuf,
    without_graphics_card: bool,
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    // Everything behind these locks is whole after every change.
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

fn refused(message: String) -> PaneError {
    PaneError::System { code: 0, message }
}

// ---- What the desk uses ----

/// The window thread the desk has to use, and what starts its browser.
pub(crate) fn open(
    thread: Arc<dyn WindowThread>,
    data_dir: PathBuf,
    without_graphics_card: bool,
) -> (Arc<dyn WindowThread>, InApp) {
    let thread = Arc::new(InTurns {
        turns: Arc::clone(&TURNS),
        thread,
    });
    let launcher = InApp {
        thread: Arc::<InTurns>::clone(&thread),
        data_dir,
        without_graphics_card,
    };
    (thread, launcher)
}

pub(crate) struct InApp {
    thread: Arc<dyn WindowThread>,
    data_dir: PathBuf,
    without_graphics_card: bool,
}

/// Chromium's parts, all of them there. A missing one would end the app later, and not only a pane.
fn parts() -> Result<Bundle, String> {
    let program = std::env::current_exe().map_err(|error| error.to_string())?;
    let parts =
        Bundle::around(&program).ok_or("the browser needs the app's bundle around the program")?;
    match parts.missing(Path::is_file) {
        Some(missing) => Err(format!("the app's bundle has no {}", missing.display())),
        None => Ok(parts),
    }
}

impl Launcher for InApp {
    fn start(&self, said: Box<dyn Fn(Said) + Send>) -> Result<Box<dyn Helper>, PaneError> {
        let (run, start) = lock(&LIFE).start(&self.data_dir).map_err(refused)?;
        let first = match start {
            Start::Load => Some(First {
                parts: parts().map_err(|why| {
                    lock(&LIFE).failed(why.clone());
                    refused(why)
                })?,
                data_dir: self.data_dir.clone(),
                without_graphics_card: self.without_graphics_card,
            }),
            Start::Reuse => None,
        };
        chromium::listen(said);
        if first.is_some() {
            *lock(&INBOX) = Inbox::default();
        }
        self.thread.run(Box::new(move || {
            if let Some(first) = first {
                FIRST.with(|waiting| *waiting.borrow_mut() = Some(first));
            }
            pump(|pump| pump.run(true, Instant::now()));
        }));
        Ok(Box::new(Running { run }))
    }

    fn keeps_files(&self) -> bool {
        lock(&LIFE).keeps_files()
    }
}

struct Running {
    run: Run,
}

impl Helper for Running {
    fn send(&mut self, message: &ToHelper, body: &[u8]) {
        // Held until the message is on its way. So the ones that waited stay before it, and Chromium does not end
        // in between.
        let mut inbox = lock(&INBOX);
        if !lock(&LIFE).hears(self.run, message) {
            return;
        }
        if let Some((message, body)) = inbox.take((message.clone(), body.to_owned())) {
            chromium::hear(message, body);
        }
    }

    fn process(&self) -> Option<u32> {
        Some(std::process::id())
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        // The app let go of its panes without a word. One that ended already hears nothing.
        self.send(&ToHelper::Quit, &[]);
    }
}

// ---- The turns ----

/// Change the pump and set the timer as it says. Both under the lock: two threads would else set the timer in the
/// other order, and it would fire later than the pump believes.
fn pump(change: impl FnOnce(&mut Pump) -> Option<Duration>) {
    let mut pump = lock(&PUMP);
    if let Some(delay) = change(&mut pump) {
        timer::set(delay);
    }
}

/// Chromium has work for the main thread in so many milliseconds. It says so on any thread.
pub(crate) fn turn_in(milliseconds: i64) {
    pump(|pump| pump.asked(milliseconds, Instant::now()));
}

/// The user quits. Answers whether that waits for the end of this turn, where [`turn`] quits again.
pub(super) fn quit_waits() -> bool {
    lock(&PUMP).quit()
}

/// Run something on the main thread, where Chromium is not in the middle of a call. Only for that thread.
pub(crate) fn later(work: impl FnOnce() + 'static) {
    if !timer::is_there() {
        // Chromium never ran, so nothing is in the middle of it.
        return work();
    }
    LATER.with(|later| later.borrow_mut().push(Box::new(work)));
    turn_in(0);
}

fn do_later() {
    let work = LATER.with(|later| std::mem::take(&mut *later.borrow_mut()));
    for work in work {
        work();
    }
}

/// The timer fired.
pub(super) fn turn() {
    if !lock(&PUMP).begin(Instant::now()) {
        return;
    }
    // What the system hands out in here is let go of now, and not when the user next moves the mouse. A page ends
    // with the last hold on its view.
    autoreleasepool(|_| do_later());
    autoreleasepool(|_| {
        let first = FIRST.with(|first| first.borrow_mut().take());
        // The app can end before this turn, and then nothing starts any more.
        if let Some(first) = first.filter(|_| lock(&LIFE).is_starting()) {
            start_chromium(first);
        } else if lock(&LIFE).is_loaded() {
            chromium::turn();
        }
    });
    pump(|pump| pump.ended(Instant::now()));
    let quits = lock(&PUMP).take_quit();
    if quits {
        application::quit();
    }
}

fn start_chromium(first: First) {
    let First {
        parts,
        data_dir,
        without_graphics_card,
    } = first;
    let ready = Box::new(|| {
        let mut inbox = lock(&INBOX);
        for (message, body) in inbox.open() {
            chromium::hear(message, body);
        }
    });
    let started = MainThreadMarker::new()
        .ok_or_else(|| "this is not the main thread".to_owned())
        .and_then(|main| {
            chromium::load_framework(&parts)?;
            application::prepare(main)?;
            application::keeping_the_apps_own(main, || {
                chromium::start(&parts, data_dir, without_graphics_card, ready)
            })
        });
    match started {
        Ok(()) => lock(&LIFE).loaded(),
        Err(why) => {
            // What the app asked for by now hears why. Nothing more comes in once it failed.
            let waiting = {
                let mut inbox = lock(&INBOX);
                lock(&LIFE).failed(why.clone());
                inbox.open()
            };
            for refusal in refusals(waiting, &why) {
                chromium::tell_app(refusal);
            }
            // No page will ever turn it.
            pump(|pump| pump.run(false, Instant::now()));
            chromium::hang_up();
        }
    }
}

// ---- A page that asks ----

pub(crate) fn wake() {
    TURNS.wake();
}

pub(crate) fn wait_for<T>(answer: &Receiver<T>, limit: Duration) -> Option<T> {
    TURNS.wait_for(answer, limit)
}

// ---- The end of a browser, and of the app ----

pub(crate) fn run_number() -> Run {
    lock(&LIFE).run()
}

/// This browser is done. Answers no when it was already.
pub(crate) fn rest(run: Run) -> bool {
    let is_over = lock(&LIFE).rest(run);
    if is_over {
        pump(|pump| pump.run(false, Instant::now()));
    }
    is_over
}

/// See [`crate::end_with_app`]. The window library's lock is held here, so this is the one place where a turn does not
/// come from the timer. In the middle of a turn Chromium cannot end. [`quit_waits`] keeps a quit out of one.
pub(crate) fn end_with_app() {
    if MainThreadMarker::new().is_none() || lock(&PUMP).is_turning() || !lock(&LIFE).end() {
        return;
    }
    let end = Instant::now() + END_LIMIT;
    chromium::close_all();
    let mut left = LAST_TURNS;
    while left > 0 {
        autoreleasepool(|_| {
            do_later();
            chromium::turn();
        });
        if !chromium::has_pages() || Instant::now() > end {
            left -= 1;
        }
        thread::sleep(Duration::from_millis(5));
    }
    // What the app still says goes nowhere now.
    *lock(&INBOX) = Inbox::default();
    chromium::shut_down();
}
