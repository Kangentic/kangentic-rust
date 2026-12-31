use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

use _rustwright::{
    RUSTWRIGHT_EVENTS_LOST, RustwrightListener, RustwrightPage, RwError, decode_wire_value,
};
use serde_json::{Value, json};

use crate::browser::{ContextOptions, fonts};
use crate::clock::Installed;
use crate::keyboard::Hands;
use crate::requests::Routes;
use crate::{Error, Result};

/// What a single command of the browser may take. Nothing that waits for a page is a single command.
pub(crate) const COMMAND: Duration = Duration::from_secs(30);

/// The name of the event that `on_event` gives a listener in place of those it was too slow for.
pub const EVENTS_LOST: &str = RUSTWRIGHT_EVENTS_LOST;

/// The pauses between two looks, in milliseconds. The last one stays.
const PAUSES: [u64; 5] = [0, 20, 50, 100, 100];

/// Waits before the next look, and says whether there is time for one.
pub(crate) fn sleep_until_next_look(turn: usize, end: Instant) -> bool {
    let left = end.saturating_duration_since(Instant::now());
    let pause = Duration::from_millis(PAUSES[turn.min(PAUSES.len() - 1)]);
    std::thread::sleep(pause.min(left));
    !left.is_zero()
}

/// Lets a look be done again when the page was just loading another one, or has a frame that is not there yet. What only reads may
/// also have been cut off in the middle. All else is the end.
pub(crate) fn unless_loading<T>(error: RwError, only_reads: bool) -> Result<Option<T>> {
    match error {
        RwError::FrameNotReady(_) | RwError::EvaluationNotDispatched => Ok(None),
        RwError::ExecutionContextDestroyed if only_reads => Ok(None),
        error => Err(error.into()),
    }
}

fn millis(limit: Duration) -> Option<f64> {
    // 0 would be no limit at all.
    Some((limit.as_secs_f64() * 1000.0).max(1.0))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
}

impl Button {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Middle => "middle",
            Self::Right => "right",
        }
    }

    pub(crate) fn part(self) -> i64 {
        match self {
            Self::Left => 1,
            Self::Right => 2,
            Self::Middle => 4,
        }
    }
}

/// What the page is told about the screen and the wishes of its user.
#[derive(Clone, Debug)]
pub struct Media {
    /// `screen` or `print`, or nothing for what it is.
    pub media: String,
    pub color_scheme: String,
    pub reduced_motion: String,
    pub forced_colors: String,
    pub contrast: String,
}

impl Default for Media {
    fn default() -> Self {
        Self {
            media: String::new(),
            color_scheme: "light".to_owned(),
            reduced_motion: "no-preference".to_owned(),
            forced_colors: "none".to_owned(),
            contrast: "no-preference".to_owned(),
        }
    }
}

/// A page. All copies are the same one, and `close` closes it.
#[derive(Clone)]
pub struct Page {
    engine: RustwrightPage,
    hands: Arc<Mutex<Hands>>,
    ears: Arc<Mutex<Vec<RustwrightListener>>>,
    clock: Arc<Mutex<Option<Installed>>>,
    routes: Arc<Mutex<Routes>>,
    scale: f64,
}

/// What a listener is told when the browser spoke faster than it could hear. An error of the page can be among it.
pub(crate) fn lost(event: &Value) -> String {
    format!(
        "{} messages of the browser were lost, so nobody knows what the page said in them",
        event["missed"]
    )
}

/// The kind of a line in the console and its words. What the browser itself writes there, such as a file that was not found, counts
/// too, but not what it says about a worker.
fn console_line(method: &str, event: &Value) -> Option<(String, String)> {
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    if method == RUSTWRIGHT_EVENTS_LOST {
        return Some(("error".to_owned(), lost(event)));
    }
    if method == "Log.entryAdded" {
        let entry = &event["entry"];
        let is_of_the_page = entry["source"] != "worker";
        return is_of_the_page.then(|| (text(&entry["level"]), text(&entry["text"])));
    }
    let words = |value: &Value| match &value["value"] {
        Value::String(words) => words.clone(),
        Value::Null => ["description", "unserializableValue", "subtype", "type"]
            .iter()
            .find_map(|part| value[*part].as_str())
            .unwrap_or_default()
            .to_owned(),
        plain => plain.to_string(),
    };
    let parts = event["args"].as_array().map(Vec::as_slice);
    let parts: Vec<String> = parts.unwrap_or_default().iter().map(words).collect();
    Some((text(&event["type"]), parts.join(" ")))
}

fn page_error(method: &str, event: &Value) -> String {
    if method == RUSTWRIGHT_EVENTS_LOST {
        return lost(event);
    }
    let details = &event["exceptionDetails"];
    let thrown = &details["exception"];
    let text = [&thrown["description"], &thrown["value"], &details["text"]]
        .into_iter()
        .find_map(Value::as_str)
        .unwrap_or_default();
    // The lines of the stack name files of the build.
    let words = text.split("\n    at ").next();
    words.unwrap_or_default().to_owned()
}

impl Page {
    fn over(engine: RustwrightPage, scale: f64) -> Self {
        Self {
            engine,
            hands: Arc::default(),
            ears: Arc::default(),
            clock: Arc::default(),
            routes: Arc::default(),
            scale,
        }
    }

    /// A page that somebody else opened.
    pub(crate) fn found(engine: RustwrightPage) -> Self {
        Self::over(engine, 1.0)
    }

    /// Sets the page up before it loads anything.
    pub(crate) fn new(engine: RustwrightPage, options: &ContextOptions) -> Result<Self> {
        let page = Self::over(engine, options.device_scale_factor);
        page.send("Page.setFontFamilies", fonts())?;
        page.set_viewport_size(options.viewport.0, options.viewport.1)?;
        page.emulate_media(&Media::default())?;
        if let Some(locale) = &options.locale {
            let languages = json!({ "userAgent": "", "acceptLanguage": locale });
            page.send("Emulation.setUserAgentOverride", languages)?;
            page.send("Emulation.setLocaleOverride", json!({ "locale": locale }))?;
        }
        if let Some(timezone) = &options.timezone {
            let zone = json!({ "timezoneId": timezone });
            page.send("Emulation.setTimezoneOverride", zone)?;
        }
        Ok(page)
    }

    pub(crate) fn engine(&self) -> &RustwrightPage {
        &self.engine
    }

    pub(crate) fn hands(&self) -> MutexGuard<'_, Hands> {
        self.hands.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn installed_clock(&self) -> MutexGuard<'_, Option<Installed>> {
        self.clock.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn routes(&self) -> MutexGuard<'_, Routes> {
        self.routes.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn weak_routes(&self) -> Weak<Mutex<Routes>> {
        Arc::downgrade(&self.routes)
    }

    /// The name that the browser has for the page, for as long as it is open.
    pub fn id(&self) -> String {
        self.engine.target_id()
    }

    /// Sends a command of the DevTools protocol, for what has no function here.
    pub fn send(&self, method: &str, params: Value) -> Result<Value> {
        Ok(self.engine.send_command(method, params, COMMAND)?)
    }

    /// Sends a command once for each of these parameters, in their order, and waits for the answers only after all are sent. The way to the
    /// browser and back can take longer than a quick press of a button.
    pub fn send_together(&self, method: &str, params: Vec<Value>) -> Result<Vec<Value>> {
        Ok(self.engine.send_commands(method, params, COMMAND)?)
    }

    /// Hands each line that the page writes to its console to the listener: its kind, such as `error`, and its words. The lines of its
    /// frames are among them, also of those of another site.
    pub fn on_console(&self, listener: impl Fn(&str, &str) + Send + 'static) -> Result<()> {
        let ear = self.engine.on_protocol_event_in_all_frames(
            &["Runtime.consoleAPICalled", "Log.entryAdded"],
            move |method, event| {
                if let Some((kind, words)) = console_line(method, event) {
                    listener(&kind, &words);
                }
            },
        );
        self.keep(ear);
        self.send("Log.enable", json!({}))?;
        Ok(self.engine.arm_console_capture()?)
    }

    /// Hands each event of the DevTools protocol with one of these names to the listener, in their order. Its domain has to be enabled with
    /// `send`. The listener must not ask the browser anything, because the browser's answers wait for it. One that is too slow hears
    /// `EVENTS_LOST` in place of what it missed.
    pub fn on_event(
        &self,
        methods: &'static [&'static str],
        listener: impl Fn(&str, &Value) + Send + 'static,
    ) {
        self.keep(self.engine.on_protocol_event(methods, listener));
    }

    fn keep(&self, ear: RustwrightListener) {
        self.ears
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(ear);
    }

    /// Waits until the listeners have heard all that the page has said until now.
    pub fn hear_out(&self, limit: Duration) -> Result<()> {
        let ears = self
            .ears
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        Ok(self.engine.flush_listeners(&ears, limit)?)
    }

    /// Hands each error that no script of the page or of its frames caught to the listener.
    pub fn on_page_error(&self, listener: impl Fn(&str) + Send + 'static) -> Result<()> {
        let methods = &["Runtime.exceptionThrown"];
        let ear = self
            .engine
            .on_protocol_event_in_all_frames(methods, move |method, event| {
                listener(&page_error(method, event));
            });
        self.keep(ear);
        Ok(self.engine.arm_console_capture()?)
    }

    /// Runs before the scripts of each page that is loaded from now on, in the order they were added.
    pub fn add_init_script(&self, script: &str) -> Result<()> {
        self.send(
            "Page.addScriptToEvaluateOnNewDocument",
            json!({ "source": script }),
        )
        .map(drop)
    }

    /// Loads an address, and waits until the page has all it asked for.
    pub fn goto(&self, url: &str, limit: Duration) -> Result<()> {
        self.engine.goto(url, Some("load"), millis(limit), None)?;
        Ok(())
    }

    pub fn reload(&self, limit: Duration) -> Result<()> {
        self.engine.reload(Some("load"), limit)?;
        Ok(())
    }

    pub fn set_content(&self, html: &str) -> Result<()> {
        let write = "(html) => new Promise((resolve) => {
          document.open();
          document.write(html);
          addEventListener('load', () => resolve(), { once: true });
          document.close();
        })";
        self.evaluate(write, &json!(html), COMMAND).map(drop)
    }

    /// The answer of a function that runs in the page and gets this value. A key whose value is `undefined` is not in it, as in JSON.
    pub fn evaluate(&self, function: &str, argument: &Value, limit: Duration) -> Result<Value> {
        let wire = self
            .engine
            .evaluate(function, Some(&argument.to_string()), millis(limit))?;
        answer_of(&wire)
    }

    /// Waits until the function says something true, looking at each frame the page draws.
    pub fn wait_for_function(
        &self,
        function: &str,
        argument: &Value,
        limit: Duration,
    ) -> Result<()> {
        let end = Instant::now() + limit;
        // Some frames at a time, so that a page that loads anew in between is no end. The frames are the browser's, also where the page
        // has a clock that stands still.
        let look = format!(
            "async (argument) => {{
              const look = ({function}\n);
              const draw = globalThis.__pwClock?.builtins.requestAnimationFrame ?? requestAnimationFrame;
              for (let frame = 0; frame < 30; frame += 1) {{
                if (await look(argument)) return true;
                await new Promise((resolve) => draw(resolve));
              }}
              return false;
            }}"
        );
        let argument = argument.to_string();
        let mut turn = 0;
        while turn == 0 || sleep_until_next_look(turn.min(1), end) {
            turn += 1;
            let left = millis(end.saturating_duration_since(Instant::now()));
            let answer = match self.engine.evaluate(&look, Some(&argument), left) {
                Ok(answer) => Some(answer),
                Err(RwError::Timeout(_)) => break,
                Err(error) => unless_loading(error, true)?,
            };
            if answer.is_some_and(|answer| answer == "true") {
                return Ok(());
            }
        }
        Err(Error::Timeout {
            limit: limit.as_millis(),
            reason: "the function said nothing true".to_owned(),
        })
    }

    pub fn set_viewport_size(&self, width: u32, height: u32) -> Result<()> {
        self.send(
            "Emulation.setDeviceMetricsOverride",
            json!({
                "mobile": false,
                "width": width,
                "height": height,
                "screenWidth": width,
                "screenHeight": height,
                "deviceScaleFactor": self.scale,
                "screenOrientation": { "angle": 0, "type": "landscapePrimary" },
            }),
        )
        .map(drop)
    }

    pub fn emulate_media(&self, how: &Media) -> Result<()> {
        let features = json!([
            { "name": "prefers-color-scheme", "value": how.color_scheme },
            { "name": "prefers-reduced-motion", "value": how.reduced_motion },
            { "name": "forced-colors", "value": how.forced_colors },
            { "name": "prefers-contrast", "value": how.contrast },
        ]);
        let media = json!({ "media": how.media, "features": features });
        self.send("Emulation.setEmulatedMedia", media).map(drop)
    }

    /// A picture of what is in the window, as PNG.
    pub fn screenshot(&self, limit: Duration) -> Result<Vec<u8>> {
        let limit = millis(limit);
        Ok(self
            .engine
            .screenshot(None, None, None, limit, Some("png"), None, None)?)
    }

    pub fn close(&self) -> Result<()> {
        Ok(self.engine.close(millis(COMMAND), false)?)
    }
}

/// What a function in the page answered, as JSON.
pub(crate) fn answer_of(wire: &str) -> Result<Value> {
    let answer = serde_json::from_str(&decode_wire_value(wire)?).map_err(RwError::from)?;
    Ok(without_undefined(answer))
}

/// The engine writes `undefined` as an object with this one key.
fn is_undefined(value: &Value) -> bool {
    value.get("__rustwright_cdp_undefined__") == Some(&Value::Bool(true))
}

/// The engine writes a zero with a sign as an object too, such as the answer of `Math.round(-0.2)`.
fn is_zero(value: &Value) -> bool {
    value.get("__rustwright_cdp_unserializable_value__") == Some(&Value::from("-0"))
}

/// As `JSON.stringify` does it: a key without a value goes, in a list its place holds `null`, and a zero has no sign.
fn without_undefined(value: Value) -> Value {
    match value {
        value if is_undefined(&value) => Value::Null,
        value if is_zero(&value) => Value::from(0),
        Value::Array(items) => items.into_iter().map(without_undefined).collect(),
        Value::Object(entries) => entries
            .into_iter()
            .filter(|(_, value)| !is_undefined(value))
            .map(|(key, value)| (key, without_undefined(value)))
            .collect(),
        value => value,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::requests::requested;

    #[test]
    fn what_was_lost_is_an_error() {
        let missed = json!({ "missed": 7 });
        let words =
            "7 messages of the browser were lost, so nobody knows what the page said in them";
        assert_eq!(page_error(RUSTWRIGHT_EVENTS_LOST, &missed), words);
        let line = console_line(RUSTWRIGHT_EVENTS_LOST, &missed);
        assert_eq!(line, Some(("error".to_owned(), words.to_owned())));
        let request = requested(RUSTWRIGHT_EVENTS_LOST, &missed);
        assert_eq!(request.map(|request| request.url).as_deref(), Some(words));
    }

    #[test]
    fn the_browser_writes_to_the_console_too() {
        let line = |source: &str| {
            let entry = json!({ "source": source, "level": "error", "text": "not found" });
            console_line("Log.entryAdded", &json!({ "entry": entry }))
        };
        let wanted = ("error".to_owned(), "not found".to_owned());
        assert_eq!(line("network"), Some(wanted));
        assert_eq!(line("worker"), None);
    }

    #[test]
    fn only_a_page_that_loads_is_looked_at_again() {
        let again = |error, only_reads| unless_loading::<()>(error, only_reads).is_ok();
        for only_reads in [true, false] {
            assert!(again(RwError::EvaluationNotDispatched, only_reads));
            assert!(again(RwError::FrameNotReady(String::new()), only_reads));
            assert!(!again(RwError::Message(String::new()), only_reads));
        }
        // A click that was cut off may have arrived.
        assert!(again(RwError::ExecutionContextDestroyed, true));
        assert!(!again(RwError::ExecutionContextDestroyed, false));
    }
}
