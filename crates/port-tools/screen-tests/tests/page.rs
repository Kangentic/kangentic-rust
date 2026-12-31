//! A page in a browser, with the names that Playwright has for all of it.
//!
//! `crates/libraries/browser-page` drives the browser, and is held there against the answers of Playwright. This adds what the
//! screen tests have around a page: one browser for each worker, the date, what a page said, and a picture when a case failed.
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::{Rc, Weak};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use kangentic_browser_page::{
    Browser, Button, Context, ContextOptions, Error, Launch, Media, Request, Route, RouteId,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::locator::{Find, Locator};
use crate::steps::{
    OUTSIDE, answer_limit, apart, date_shift, from_script, is_failing, must, page_now, step_limit,
};

/// What the page of the rig says for the run, and which test ids it drew.
const NOTE: &str = "[port-rig] ";
const DRAWN: &str = "[port-rig-drawn] ";
/// The editor library's errors that the app caught and wrote to the console.
const EDITOR_ERROR: &str = "[MONACO]";
/// Errors of the editor library that the app leaves alone, because nothing breaks with them.
const BENIGN: [&str; 2] = [
    "TextModel got disposed before DiffEditorWidget model got reset",
    "trying to pop an empty stack",
];
const KEPT_PER_CASE: usize = 30;
/// How long a browser may take to say that it is there.
const PATIENCE: Duration = Duration::from_secs(10);

/// A function that gets the milliseconds.
const MOVE_DATE: &str = include_str!("date.js");
/// Switches for a test that reads a terminal's text: without WebGL its rows are text in the page and no picture.
pub const TERMINAL_TEXT: &[&str] = &["--disable-webgl", "--disable-webgl2"];

/// What a page said while a case ran.
#[derive(Default)]
pub struct Said {
    pub notes: Vec<String>,
    pub console: Vec<String>,
    pub page_errors: Vec<String>,
    /// Test ids that the app drew.
    pub drawn: Vec<String>,
    /// Every error, also one that came twice.
    all_errors: Vec<String>,
    /// Every error in the console, whole and also one that came twice.
    all_console_errors: Vec<String>,
    /// Every line of the console with its kind, such as `warning`.
    all_console_lines: Vec<(String, String)>,
}

fn keep(list: &mut Vec<String>, text: &str) {
    let text: String = text.chars().take(600).collect();
    if list.len() < KEPT_PER_CASE && !list.contains(&text) {
        list.push(text);
    }
}

thread_local! {
    /// The browsers of this worker, by the switches they were started with.
    static BROWSERS: RefCell<BTreeMap<String, Browser>> = const { RefCell::new(BTreeMap::new()) };
    static SAID: Arc<Mutex<Said>> = Arc::default();
    /// The pages of this worker that are open.
    static OPEN: RefCell<Vec<Weak<Tab>>> = const { RefCell::new(Vec::new()) };
    /// Where a picture of a page goes when its case has failed.
    static PICTURES: RefCell<Option<(String, usize)>> = const { RefCell::new(None) };
}

/// Waits until all that the open pages have said is kept.
fn hear_open_pages() {
    let open = OPEN.with_borrow_mut(|open| {
        open.retain(|tab| tab.strong_count() > 0);
        open.clone()
    });
    for tab in open.iter().filter_map(Weak::upgrade) {
        tab.hear_out();
    }
}

/// Takes what the pages of this worker said since the last time.
pub fn take_said() -> Said {
    hear_open_pages();
    SAID.with(|said| std::mem::take(&mut *said.lock().unwrap_or_else(PoisonError::into_inner)))
}

/// The errors that no code of the page caught since the case began, and those of the editor library, which the app catches. An error
/// that comes twice is there twice.
#[must_use]
pub fn page_errors() -> Vec<String> {
    hear_open_pages();
    SAID.with(|said| {
        said.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .all_errors
            .clone()
    })
}

/// The same without those that the app leaves alone.
#[must_use]
pub fn unexpected_errors() -> Vec<String> {
    let mut errors = page_errors();
    errors.retain(|error| !BENIGN.iter().any(|benign| error.contains(benign)));
    errors
}

/// The errors that stand in the console since the case began, whoever wrote them.
#[must_use]
pub fn console_errors() -> Vec<String> {
    hear_open_pages();
    SAID.with(|said| {
        said.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .all_console_errors
            .clone()
    })
}

/// All that stands in the console since the case began, each line after its kind, such as `log` or `warning`.
#[must_use]
pub fn console_lines() -> Vec<(String, String)> {
    hear_open_pages();
    SAID.with(|said| {
        said.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .all_console_lines
            .clone()
    })
}

/// The start of the path for the pictures of the case that runs.
pub fn picture_as(path: String) {
    PICTURES.set(Some((path, 0)));
}

/// Whether this worker's browsers still answer. If not, it forgets them, and the next page gets new ones.
pub fn are_browsers_well() -> bool {
    let are_well =
        BROWSERS.with_borrow(|browsers| browsers.values().all(|browser| browser.answers(PATIENCE)));
    if !are_well {
        BROWSERS.take();
    }
    are_well
}

/// Where the words of a page are kept. It can go to another thread that opens pages, so that they are heard from their first word on.
#[derive(Clone)]
pub struct Ears(Arc<Mutex<Said>>);

/// Those of the case that runs on this thread.
pub fn ears() -> Ears {
    Ears(SAID.with(Arc::clone))
}

/// The browser of this worker with these switches, and without the others. All cases of a worker share it: each page has a context of
/// its own, so nothing goes from one case to the next but the clipboard.
#[track_caller]
pub fn browser(whole: bool, switches: &[&str], without: &[&str]) -> Browser {
    let program = if whole {
        "PORT_SPEC_WHOLE_CHROMIUM"
    } else {
        "PORT_SPEC_CHROMIUM"
    };
    let (with, without_them) = (switches.join(" "), without.join(" "));
    let key = format!("{program} {with} without {without_them}");
    let running = BROWSERS.with_borrow(|browsers| browsers.get(&key).cloned());
    if let Some(browser) = running.filter(Browser::is_connected) {
        return browser;
    }
    let how = Launch {
        program: Some(from_script(program).into()),
        switches: switches.iter().map(ToString::to_string).collect(),
        without: without.iter().map(ToString::to_string).collect(),
    };
    let started = must("Chromium", Browser::launch(&how));
    BROWSERS.with_borrow_mut(|browsers| browsers.insert(key, started.clone()));
    started
}

/// The browser that most cases have, for what is not about a page of the app.
#[track_caller]
pub fn plain_browser() -> Browser {
    browser(false, &[], &[])
}

/// Ends the browsers of this worker.
pub fn close_browsers() {
    for browser in BROWSERS.take().into_values() {
        // One that has ended already is what this wants.
        let _ = browser.close();
    }
}

struct Tab {
    inner: kangentic_browser_page::Page,
    /// Without one the page belongs to a program, which closes it.
    context: Option<Rc<Context>>,
    is_drawn_late: bool,
}

impl Tab {
    fn hear_out(&self) {
        // A program can have closed its page, and then nobody can ask it. One that still answers has something to say.
        if let Err(error) = self.inner.hear_out(PATIENCE)
            && (self.context.is_some()
                || self
                    .inner
                    .evaluate("() => true", &Value::Null, PATIENCE)
                    .is_ok())
        {
            let words = format!("nobody knows all that the page said: {error}");
            SAID.with(|said| {
                let mut said = said.lock().unwrap_or_else(PoisonError::into_inner);
                keep(&mut said.page_errors, &words);
                said.all_errors.push(words);
            });
        }
    }
}

impl Drop for Tab {
    /// Nothing here may panic, because a page also goes away while a failed case ends.
    fn drop(&mut self) {
        let picture = PICTURES.with_borrow_mut(|place| {
            place
                .as_mut()
                .filter(|_| is_failing())
                .map(|(path, count)| {
                    *count += 1;
                    format!("{path}-{count}.png")
                })
        });
        let close = std::panic::AssertUnwindSafe(|| {
            self.hear_out();
            if let Some(file) = picture
                && let Ok(picture) = self.inner.screenshot(PATIENCE)
            {
                let _ = std::fs::write(file, picture);
            }
            // The last page of a context takes it along.
            let _ = match &self.context {
                Some(context) if Rc::strong_count(context) == 1 => context.close(),
                Some(_) => self.inner.close(),
                None => Ok(()),
            };
        });
        // The case that owned it can have used up its time.
        apart(OUTSIDE, || {
            let _ = std::panic::catch_unwind(close);
        });
    }
}

/// A page. It closes when the last copy of it goes away.
#[derive(Clone)]
pub struct Page(Rc<Tab>);

/// How a page is opened. `Open::default()` is a window of 1280 by 720, which is what Playwright gives.
#[derive(Default)]
pub struct Open {
    /// The browser that people have, without its window. The usual one is a shell that starts sooner and leaves some parts out.
    pub whole: bool,
    pub switches: &'static [&'static str],
    /// Left out of those that every browser has.
    pub without: &'static [&'static str],
    pub size: Option<(u32, u32)>,
    pub scale: Option<f64>,
    pub permissions: &'static [&'static str],
    /// `en-US` without it.
    pub locale: Option<&'static str>,
    /// That of the computer without it.
    pub timezone: Option<&'static str>,
}

impl Page {
    /// A page in a context of its own, on the date of the screen tests.
    #[track_caller]
    pub fn open(how: &Open) -> Self {
        let options = ContextOptions {
            viewport: how.size.unwrap_or((1280, 720)),
            device_scale_factor: how.scale.unwrap_or(1.0),
            locale: Some(how.locale.unwrap_or("en-US").to_owned()),
            timezone: how.timezone.map(ToOwned::to_owned),
            permissions: how.permissions.iter().map(ToString::to_string).collect(),
        };
        let context = must(
            "a new context",
            browser(how.whole, how.switches, how.without).new_context(options),
        );
        Self::new_in(Rc::new(context))
    }

    #[track_caller]
    fn new_in(context: Rc<Context>) -> Self {
        let inner = must("a new page", context.new_page());
        must("the ears of a page", ears().hear(&inner));
        // First of all scripts, so that the page and what a test puts into it have one date. The web demo has a date of its own.
        if let Some(shift) = date_shift() {
            let date = format!("({})({shift})", MOVE_DATE.trim_end());
            must("the date of a page", inner.add_init_script(&date));
        }
        Self::over(Tab {
            inner,
            context: Some(context),
            is_drawn_late: false,
        })
    }

    /// The page of a program, which opens and closes it. `Ears` have to hear it already. The program of the port draws nothing yet when
    /// its page has loaded, and a page that is `drawn_late` counts as loaded only after that.
    pub fn of_program(inner: kangentic_browser_page::Page, is_drawn_late: bool) -> Self {
        Self::over(Tab {
            inner,
            context: None,
            is_drawn_late,
        })
    }

    fn over(tab: Tab) -> Self {
        let tab = Rc::new(tab);
        OPEN.with_borrow_mut(|open| open.push(Rc::downgrade(&tab)));
        Self(tab)
    }

    pub fn engine(&self) -> &kangentic_browser_page::Page {
        &self.0.inner
    }

    /// Runs before the scripts of each page that is loaded from now on.
    #[track_caller]
    pub fn add_init_script(&self, script: &str) {
        must("a script", self.engine().add_init_script(script));
    }

    #[track_caller]
    pub fn goto(&self, url: &str) {
        if let Err(error) = self.try_goto(url) {
            panic!("goto {url}: {error}");
        }
    }

    pub fn try_goto(&self, url: &str) -> Result<(), Error> {
        self.engine().goto(url, step_limit(None))
    }

    #[track_caller]
    pub fn reload(&self) {
        must("reload", self.engine().reload(step_limit(None)));
        if self.0.is_drawn_late {
            let drawn = self.try_wait_for_selector("#root > *", "attached", 30_000);
            must("the first thing on a page that loaded again", drawn);
        }
    }

    #[track_caller]
    pub fn set_content(&self, html: &str) {
        must("a page's own text", self.engine().set_content(html));
    }

    /// Adds these rules to the page that is loaded now.
    #[track_caller]
    pub fn add_style_tag(&self, rules: &str) {
        self.evaluate_with(
            "(rules) => {
              const style = document.createElement('style');
              style.append(rules);
              document.head.append(style);
            }",
            rules,
        );
    }

    /// The answer of a function that runs in the page.
    #[track_caller]
    pub fn evaluate(&self, function: &str) -> Value {
        self.evaluate_with(function, Value::Null)
    }

    /// The same, with a value that the function gets.
    #[track_caller]
    pub fn evaluate_with(&self, function: &str, argument: impl Serialize) -> Value {
        let engine = self.engine();
        match engine.evaluate(function, &json!(argument), answer_limit()) {
            Ok(answer) => answer,
            Err(error) => panic!("a function in the page: {error}\n{function}"),
        }
    }

    /// The answer as a type of the test.
    #[track_caller]
    pub fn read<T: DeserializeOwned>(&self, function: &str, argument: impl Serialize) -> T {
        let answer = self.evaluate_with(function, argument);
        match serde_json::from_value(answer.clone()) {
            Ok(value) => value,
            Err(error) => panic!("{answer} is not what the test reads: {error}"),
        }
    }

    /// Waits until the function says true, looking at each frame the page draws.
    #[track_caller]
    pub fn wait_for_function(&self, function: &str, argument: impl Serialize, limit: u64) {
        let limit = step_limit(Some(limit));
        let answer = self
            .engine()
            .wait_for_function(function, &json!(argument), limit);
        if let Err(error) = answer {
            panic!("waiting for a function in the page: {error}\n{function}");
        }
    }

    /// Waits for the first element that is there and can be seen. More than one is fine.
    #[track_caller]
    pub fn wait_for_selector(&self, selector: &str, limit: u64) {
        let is_name = selector == "text=Kangentic";
        let goes_on = is_name && std::env::var_os("PORT_SPEC_WITHOUT_NAME").is_some();
        let limit = if goes_on { 500 } else { limit };
        match self.try_wait_for_selector(selector, "visible", limit) {
            Ok(()) => {}
            Err(Error::Timeout { .. }) if goes_on => SAID.with(|said| {
                let note = json!({ "kind": "no-name", "about": "the page does not draw its name" });
                keep(
                    &mut said.lock().unwrap_or_else(PoisonError::into_inner).notes,
                    &note.to_string(),
                );
            }),
            Err(error) => panic!("waiting for locator('{selector}'): {error}"),
        }
    }

    pub fn try_wait_for_selector(
        &self,
        selector: &str,
        state: &str,
        limit: u64,
    ) -> Result<(), Error> {
        let limit = step_limit(Some(limit));
        self.engine()
            .wait_for_selector(selector, state, false, limit)
    }

    #[track_caller]
    pub fn press(&self, keys: &str) {
        must(keys, self.engine().keyboard_press(keys));
    }

    #[track_caller]
    pub fn key_down(&self, key: &str) {
        must(key, self.engine().key_down(key));
    }

    #[track_caller]
    pub fn key_up(&self, key: &str) {
        must(key, self.engine().key_up(key));
    }

    /// Types a text key by key, into whatever has the focus.
    #[track_caller]
    pub fn type_text(&self, text: &str) {
        must("typing", self.engine().keyboard_type(text));
    }

    /// Puts a text where the cursor is, without a key.
    #[track_caller]
    pub fn insert_text(&self, text: &str) {
        must("a text", self.engine().insert_text(text));
    }

    /// Sends a command of the DevTools protocol, for what has no function here.
    #[track_caller]
    pub fn send(&self, method: &str, params: Value) -> Value {
        must(method, self.engine().send(method, params))
    }

    /// Sends a command once for each of these parameters, in their order, without waiting for an answer in between.
    #[track_caller]
    pub fn send_together(&self, method: &str, params: Vec<Value>) {
        must(method, self.engine().send_together(method, params));
    }

    /// How wide and how high the window of the page is.
    #[track_caller]
    pub fn viewport_size(&self) -> (f64, f64) {
        self.read("() => [innerWidth, innerHeight]", Value::Null)
    }

    #[track_caller]
    pub fn mouse_move(&self, x: f64, y: f64) {
        self.mouse_move_in(x, y, 1);
    }

    /// Moves the mouse there in as many steps.
    #[track_caller]
    pub fn mouse_move_in(&self, x: f64, y: f64, steps: u32) {
        must("the mouse", self.engine().mouse_move(x, y, steps));
    }

    #[track_caller]
    pub fn mouse_down(&self) {
        must("the mouse", self.engine().mouse_down(Button::Left));
    }

    #[track_caller]
    pub fn mouse_up(&self) {
        must("the mouse", self.engine().mouse_up(Button::Left));
    }

    #[track_caller]
    pub fn mouse_click(&self, x: f64, y: f64) {
        must("the mouse", self.engine().mouse_click(x, y));
    }

    #[track_caller]
    pub fn mouse_wheel(&self, x: f64, y: f64) {
        must("the wheel", self.engine().mouse_wheel(x, y));
    }

    #[track_caller]
    pub fn set_viewport_size(&self, width: u32, height: u32) {
        must(
            "another size",
            self.engine().set_viewport_size(width, height),
        );
    }

    #[track_caller]
    pub fn emulate_media(&self, how: &Media) {
        must("another medium", self.engine().emulate_media(how));
    }

    /// Gives the page a clock that the test moves, in milliseconds. It begins at this date, or at the page's own, and goes on by itself
    /// until it is paused. Install it before the page loads, so that all its timers are of this clock.
    #[track_caller]
    pub fn install_clock(&self, time: Option<i64>) {
        let now = page_now();
        let installed = self.engine().clock().install(time.unwrap_or(now), now);
        must("a clock", installed);
    }

    /// Goes on to this date and stands still there. Each timer until then rings once at most.
    #[track_caller]
    pub fn pause_clock_at(&self, time: i64) {
        must("a paused clock", self.engine().clock().pause_at(time));
    }

    #[track_caller]
    pub fn resume_clock(&self) {
        must("a clock that goes on", self.engine().clock().resume());
    }

    /// Jumps ahead. Each timer until then rings once at most.
    #[track_caller]
    pub fn fast_forward(&self, ticks: i64) {
        must("a later time", self.engine().clock().fast_forward(ticks));
    }

    /// Goes ahead, and rings each timer as often as it is due.
    #[track_caller]
    pub fn run_for(&self, ticks: i64) {
        must("a later time", self.engine().clock().run_for(ticks));
    }

    /// Hands the requests that `is_wanted` says yes to over to the handler, in place of the server.
    #[track_caller]
    pub fn route(
        &self,
        is_wanted: impl Fn(&Request) -> bool + Send + Sync + 'static,
        handler: impl Fn(Route) + Send + Sync + 'static,
    ) -> RouteId {
        must("a route", self.engine().route(is_wanted, handler))
    }

    #[track_caller]
    pub fn unroute(&self, id: RouteId) {
        must("no route", self.engine().unroute(id));
    }

    /// Hands each request of the page to the listener. Call it before the page loads.
    #[track_caller]
    pub fn on_request(&self, listener: impl Fn(&Request) + Send + 'static) {
        must("the ears of a page", self.engine().on_request(listener));
    }
}

impl Find for Page {
    fn locator(&self, selector: &str) -> Locator {
        Locator::new(self.clone(), selector.to_owned())
    }
}

impl Ears {
    /// Keeps what a page says with the case that runs.
    pub fn hear(&self, page: &kangentic_browser_page::Page) -> Result<(), Error> {
        let said = Arc::clone(&self.0);
        let for_errors = Arc::clone(&said);
        page.on_console(move |kind, text| {
            let mut said = said.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(ids) = text.strip_prefix(DRAWN) {
                let ids: Vec<String> = serde_json::from_str(ids).unwrap_or_default();
                said.drawn.extend(ids);
            } else if let Some(note) = text.strip_prefix(NOTE) {
                keep(&mut said.notes, note);
            } else {
                said.all_console_lines
                    .push((kind.to_owned(), text.to_owned()));
            }
            if kind == "error" {
                keep(&mut said.console, text);
                said.all_console_errors.push(text.to_owned());
                if text.starts_with(EDITOR_ERROR) {
                    said.all_errors.push(text.to_owned());
                }
            }
        })?;
        page.on_page_error(move |error| {
            let mut said = for_errors.lock().unwrap_or_else(PoisonError::into_inner);
            keep(&mut said.page_errors, error);
            said.all_errors.push(error.to_owned());
        })
    }
}
