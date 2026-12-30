//! Elements of a page, found anew each time something is done with them. The names and the selectors are those of Playwright.
use std::time::Duration;

pub use kangentic_browser_page::{Area, Button, Click, Text};
use kangentic_browser_page::{Error, Page as Engine};
use serde::Serialize;
use serde_json::{Value, json};

use crate::page::Page;
use crate::steps::step_limit;

/// A regular expression as JavaScript writes it, without its slashes.
pub fn pattern(source: &str, flags: &str) -> Text {
    Text::Pattern {
        source: source.to_owned(),
        flags: flags.to_owned(),
    }
}

/// `"words"i`, or `"words"s` when the case of the letters and the whole text count.
fn in_text(text: &Text, exact: bool) -> String {
    match text {
        Text::Words(words) => format!("{}{}", json!(words), if exact { 's' } else { 'i' }),
        Text::Pattern { source, flags } => slashed(source, flags),
    }
}

fn in_attribute(text: &Text, exact: bool) -> String {
    match text {
        Text::Words(words) => {
            let words = words.replace('\\', "\\\\").replace('"', "\\\"");
            format!("\"{words}\"{}", if exact { 's' } else { 'i' })
        }
        Text::Pattern { source, flags } => slashed(source, flags),
    }
}

/// A pattern inside a selector. A quote or `>>` would end the part it is in.
fn slashed(source: &str, flags: &str) -> String {
    let mut text = String::from("/");
    let mut is_escaped = false;
    for letter in source.chars() {
        if matches!(letter, '"' | '\'' | '`') && !is_escaped {
            text.push('\\');
        }
        is_escaped = letter == '\\' && !is_escaped;
        text.push(letter);
    }
    format!("{}/{flags}", text.replace(">>", "\\>\\>"))
}

/// What an element is for a screen reader, such as `Role::named("button", "Cancel")`.
#[derive(Clone, Debug)]
pub struct Role {
    role: &'static str,
    name: Option<Text>,
    exact: bool,
    states: Vec<(&'static str, String)>,
}

impl Role {
    pub fn of(role: &'static str) -> Self {
        Self {
            role,
            name: None,
            exact: false,
            states: Vec::new(),
        }
    }

    /// The name can hold more than these words.
    pub fn named(role: &'static str, name: impl Into<Text>) -> Self {
        Self {
            name: Some(name.into()),
            ..Self::of(role)
        }
    }

    /// Only the whole name, letter by letter.
    pub fn exactly(role: &'static str, name: impl Into<Text>) -> Self {
        Self {
            exact: true,
            ..Self::named(role, name)
        }
    }

    /// One of `checked`, `disabled`, `expanded`, `include-hidden`, `level`, `pressed`, `selected`.
    pub fn with(mut self, state: &'static str, value: impl ToString) -> Self {
        self.states.push((state, value.to_string()));
        self
    }

    fn selector(&self) -> String {
        let mut text = format!("internal:role={}", self.role);
        for (state, value) in &self.states {
            text.push_str(&format!("[{state}={value}]"));
        }
        if let Some(name) = &self.name {
            text.push_str(&format!("[name={}]", in_attribute(name, self.exact)));
        }
        text
    }
}

/// How elements are found, in a page or inside other elements.
pub trait Find {
    /// By a CSS selector, or `text=` and the words.
    fn locator(&self, selector: &str) -> Locator;

    /// What stands inside of the one frame with this selector, of whatever site it is.
    fn frame_locator(&self, selector: &str) -> Locator {
        self.locator(&format!("{selector} >> internal:control=enter-frame"))
    }

    fn get_by_test_id(&self, id: &str) -> Locator {
        let id = in_attribute(&Text::from(id), true);
        self.locator(&format!("internal:testid=[data-testid={id}]"))
    }

    fn get_by_role(&self, role: &Role) -> Locator {
        self.locator(&role.selector())
    }

    fn get_by_text(&self, text: impl Into<Text>) -> Locator {
        self.locator(&format!("internal:text={}", in_text(&text.into(), false)))
    }

    fn get_by_text_exactly(&self, text: impl Into<Text>) -> Locator {
        self.locator(&format!("internal:text={}", in_text(&text.into(), true)))
    }

    fn get_by_label(&self, text: impl Into<Text>) -> Locator {
        self.locator(&format!("internal:label={}", in_text(&text.into(), false)))
    }

    fn get_by_label_exactly(&self, text: impl Into<Text>) -> Locator {
        self.locator(&format!("internal:label={}", in_text(&text.into(), true)))
    }

    fn get_by_placeholder(&self, text: impl Into<Text>) -> Locator {
        self.locator(&format!(
            "internal:attr=[placeholder={}]",
            in_attribute(&text.into(), false)
        ))
    }

    fn get_by_alt_text(&self, text: impl Into<Text>) -> Locator {
        self.locator(&format!(
            "internal:attr=[alt={}]",
            in_attribute(&text.into(), false)
        ))
    }

    fn get_by_title(&self, text: impl Into<Text>) -> Locator {
        self.locator(&format!(
            "internal:attr=[title={}]",
            in_attribute(&text.into(), false)
        ))
    }
}

#[derive(Clone)]
pub struct Locator {
    page: Page,
    selector: String,
}

impl Find for Locator {
    fn locator(&self, selector: &str) -> Locator {
        self.then(selector)
    }
}

impl Locator {
    pub fn new(page: Page, selector: String) -> Self {
        Self { page, selector }
    }

    pub fn page(&self) -> &Page {
        &self.page
    }

    pub fn selector(&self) -> &str {
        &self.selector
    }

    fn then(&self, part: &str) -> Self {
        Self {
            page: self.page.clone(),
            selector: format!("{} >> {part}", self.selector),
        }
    }

    pub fn first(&self) -> Self {
        self.then("nth=0")
    }

    pub fn last(&self) -> Self {
        self.then("nth=-1")
    }

    pub fn nth(&self, place: usize) -> Self {
        self.then(&format!("nth={place}"))
    }

    pub fn or(&self, other: &Self) -> Self {
        self.then(&format!("internal:or={}", json!(other.selector)))
    }

    /// Those that the other one finds too.
    pub fn and(&self, other: &Self) -> Self {
        self.then(&format!("internal:and={}", json!(other.selector)))
    }

    /// Those that hold this text somewhere inside.
    pub fn having_text(&self, text: impl Into<Text>) -> Self {
        self.then(&format!(
            "internal:has-text={}",
            in_text(&text.into(), false)
        ))
    }

    pub fn having_no_text(&self, text: impl Into<Text>) -> Self {
        self.then(&format!(
            "internal:has-not-text={}",
            in_text(&text.into(), false)
        ))
    }

    /// Those with such an element inside.
    pub fn having(&self, other: &Self) -> Self {
        self.then(&format!("internal:has={}", json!(other.selector)))
    }

    pub fn having_no(&self, other: &Self) -> Self {
        self.then(&format!("internal:has-not={}", json!(other.selector)))
    }

    /// Does something with exactly one element, in the time this step has. More than one is an error.
    #[track_caller]
    fn must<T>(
        &self,
        what: &str,
        act: impl FnOnce(&Engine, &str, Duration) -> Result<T, Error>,
    ) -> T {
        match act(self.page.engine(), &self.selector, step_limit(None)) {
            Ok(answer) => answer,
            Err(error) => panic!("{what}, waiting for locator('{}'): {error}", self.selector),
        }
    }

    #[track_caller]
    pub fn click(&self) {
        self.click_with(Click::default());
    }

    #[track_caller]
    pub fn click_with(&self, how: Click) {
        self.must("click", |page, selector, limit| {
            page.click(selector, how, limit)
        });
    }

    pub fn try_click(&self, limit: u64) -> Result<(), Error> {
        let limit = step_limit(Some(limit));
        self.page
            .engine()
            .click(&self.selector, Click::default(), limit)
    }

    #[track_caller]
    pub fn dblclick(&self) {
        self.click_with(Click {
            count: 2,
            ..Click::default()
        });
    }

    #[track_caller]
    pub fn right_click(&self) {
        self.click_with(Click {
            button: Button::Right,
            ..Click::default()
        });
    }

    /// A click while this key is held, such as `ControlOrMeta`.
    #[track_caller]
    pub fn click_holding(&self, key: &str) {
        self.page.key_down(key);
        self.click();
        self.page.key_up(key);
    }

    #[track_caller]
    pub fn hover(&self) {
        self.must("hover", Engine::hover);
    }

    #[track_caller]
    pub fn focus(&self) {
        self.must("focus", Engine::focus);
    }

    #[track_caller]
    pub fn blur(&self) {
        self.must("blur", Engine::blur);
    }

    #[track_caller]
    pub fn fill(&self, text: &str) {
        self.must("fill", |page, selector, limit| {
            page.fill(selector, text, limit)
        });
    }

    #[track_caller]
    pub fn press(&self, keys: &str) {
        self.must("press", |page, selector, limit| {
            page.press(selector, keys, limit)
        });
    }

    #[track_caller]
    pub fn press_sequentially(&self, text: &str) {
        self.must("type", |page, selector, limit| {
            page.press_sequentially(selector, text, limit)
        });
    }

    #[track_caller]
    pub fn check(&self) {
        self.must("check", |page, selector, limit| {
            page.set_checked(selector, true, limit)
        });
    }

    #[track_caller]
    pub fn uncheck(&self) {
        self.must("uncheck", |page, selector, limit| {
            page.set_checked(selector, false, limit)
        });
    }

    /// Chooses the option with this value or this label.
    #[track_caller]
    pub fn select_option(&self, option: &str) {
        self.must("select", |page, selector, limit| {
            page.select_option(selector, option, limit)
        });
    }

    #[track_caller]
    pub fn drag_to(&self, target: &Self) {
        self.must("drag", |page, selector, limit| {
            page.drag_and_drop(selector, &target.selector, limit)
        });
    }

    #[track_caller]
    pub fn dispatch_event(&self, kind: &str, event: &Value) {
        self.must("an event", |page, selector, limit| {
            page.dispatch_event(selector, kind, event, limit)
        });
    }

    #[track_caller]
    fn wait_for(&self, state: &str, limit: u64) {
        self.must(state, |page, selector, _| {
            page.wait_for_selector(selector, state, true, step_limit(Some(limit)))
        });
    }

    /// Whether it came to be `visible`, `hidden`, `attached` or `detached` in this time. Whatever else keeps the page from looking,
    /// such as two elements, is no answer.
    #[must_use]
    #[track_caller]
    pub fn comes_to_be(&self, state: &str, limit: u64) -> bool {
        let limit = step_limit(Some(limit));
        let page = self.page.engine();
        match page.wait_for_selector(&self.selector, state, true, limit) {
            Ok(()) => true,
            Err(Error::Timeout { .. }) => false,
            Err(error) => panic!("{state}, waiting for locator('{}'): {error}", self.selector),
        }
    }

    #[track_caller]
    pub fn wait_visible(&self, limit: u64) {
        self.wait_for("visible", limit);
    }

    #[track_caller]
    pub fn wait_hidden(&self, limit: u64) {
        self.wait_for("hidden", limit);
    }

    #[track_caller]
    pub fn wait_attached(&self, limit: u64) {
        self.wait_for("attached", limit);
    }

    #[track_caller]
    pub fn wait_detached(&self, limit: u64) {
        self.wait_for("detached", limit);
    }

    /// Right now, without waiting.
    #[must_use]
    #[track_caller]
    pub fn is_visible(&self) -> bool {
        self.must("is it visible", |page, selector, _| {
            page.is_visible(selector)
        })
    }

    /// Right now, without waiting.
    #[must_use]
    #[track_caller]
    pub fn count(&self) -> usize {
        self.must("a count", |page, selector, _| page.count(selector))
    }

    #[must_use]
    #[track_caller]
    pub fn is_enabled(&self) -> bool {
        self.must("is it enabled", Engine::is_enabled)
    }

    #[must_use]
    #[track_caller]
    pub fn is_checked(&self) -> bool {
        self.must("is it checked", Engine::is_checked)
    }

    #[track_caller]
    pub fn inner_text(&self) -> String {
        self.must("its text", Engine::inner_text)
    }

    #[track_caller]
    pub fn text_content(&self) -> String {
        self.must("its text", Engine::text_content)
    }

    #[track_caller]
    pub fn input_value(&self) -> String {
        self.must("its value", Engine::input_value)
    }

    #[track_caller]
    pub fn get_attribute(&self, name: &str) -> Option<String> {
        self.must(name, |page, selector, limit| {
            page.get_attribute(selector, name, limit)
        })
    }

    /// The answer of a function that gets the element. It waits until there is one.
    #[track_caller]
    pub fn evaluate(&self, function: &str) -> Value {
        self.evaluate_with(function, Value::Null)
    }

    #[track_caller]
    pub fn evaluate_with(&self, function: &str, argument: impl Serialize) -> Value {
        let argument = json!(argument);
        self.must(function, |page, selector, limit| {
            page.eval_on_selector(selector, function, &argument, limit)
        })
    }

    /// The answer of a function that gets a list of all of them, which can be empty.
    #[track_caller]
    pub fn evaluate_all(&self, function: &str) -> Value {
        self.must(function, |page, selector, _| {
            page.eval_on_selector_all(selector, function)
        })
    }

    /// The text of each of them right now, in their order.
    #[track_caller]
    pub fn all_text_contents(&self) -> Vec<String> {
        let texts = self.evaluate_all("(all) => all.map((one) => one.textContent ?? '')");
        serde_json::from_value(texts).expect("a list of texts")
    }

    /// Marks the whole text, of a field or of any other element. It waits until that shows.
    #[track_caller]
    pub fn select_text(&self) {
        self.must("a text to mark", |page, selector, limit| {
            page.wait_for_selector(selector, "visible", true, limit)
        });
        self.evaluate(
            "(element) => {
              element.scrollIntoViewIfNeeded();
              if (element instanceof HTMLInputElement || element instanceof HTMLTextAreaElement) {
                element.select();
                element.focus();
                return;
              }
              const range = document.createRange();
              range.selectNodeContents(element);
              const selection = getSelection();
              selection.removeAllRanges();
              selection.addRange(range);
            }",
        );
    }

    /// Scrolls until it is in view. One that is in view stays where it is, and one that is not drawn yet is waited for.
    #[track_caller]
    pub fn scroll_into_view(&self) {
        self.must("visible", |page, selector, limit| {
            page.wait_for_selector(selector, "visible", true, limit)
        });
        self.evaluate("(element) => { element.scrollIntoViewIfNeeded(); }");
    }

    /// A picture of it as PNG, in base64. It has to be in view.
    #[track_caller]
    pub fn screenshot(&self) -> String {
        let Area {
            x,
            y,
            width,
            height,
        } = self.bounding_box();
        let clip = json!({ "x": x, "y": y, "width": width, "height": height, "scale": 1 });
        let how = json!({ "format": "png", "clip": clip });
        let answer = self.page.send("Page.captureScreenshot", how);
        match answer["data"].as_str() {
            Some(picture) => picture.to_owned(),
            None => panic!("no picture of {}", self.selector),
        }
    }

    /// Where it is on the page. An element that is there and drawn nowhere has none.
    #[track_caller]
    pub fn try_bounding_box(&self) -> Option<Area> {
        self.must("its place", Engine::bounding_box)
    }

    #[track_caller]
    pub fn bounding_box(&self) -> Area {
        match self.try_bounding_box() {
            Some(area) => area,
            None => panic!("{} is drawn nowhere", self.selector),
        }
    }
}
