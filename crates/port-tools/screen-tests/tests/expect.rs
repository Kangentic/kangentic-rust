//! Assertions that wait, with the names and the times of Playwright.
//!
//! The browser's page decides each one, so spaces, shadow roots, accessible names and what counts as visible are judged where
//! they are. `crates/libraries/browser-page` holds them against the answers of Playwright.
use std::fmt::Debug;
use std::time::{Duration, Instant};

use kangentic_browser_page::{Check, Text};
use serde::Serialize;

use crate::counted::{count, uncounted};
use crate::locator::{Find, Locator};
use crate::page::Page;
use crate::steps::{attempt, is_over, left, step_limit};

/// What an assertion waits when nobody says otherwise.
const USUAL: u64 = 5_000;
/// The pauses between two looks. The last one stays.
const PAUSES: &[u64] = &[100, 250, 500, 1_000];

pub fn expect(locator: &Locator) -> Expect<'_> {
    Expect {
        locator,
        is_not: false,
        may_go: false,
        limit: USUAL,
    }
}

/// Waits until the page has this title.
#[track_caller]
pub fn expect_title(page: &Page, title: impl Into<Text>) {
    // The browser takes the title from there, and a drawing can have elements of that name too.
    let title_of_page = page.locator("head > title");
    count("toHaveTitle");
    uncounted(|| expect(&title_of_page).to_have_text(title));
}

#[must_use]
pub struct Expect<'a> {
    locator: &'a Locator,
    is_not: bool,
    may_go: bool,
    limit: u64,
}

impl Expect<'_> {
    pub fn not(mut self) -> Self {
        self.is_not = !self.is_not;
        self
    }

    pub fn timeout(mut self, milliseconds: u64) -> Self {
        self.limit = milliseconds;
        self
    }

    /// For a toast that has no time of its own, so that it goes only when somebody closes it. Also for a part of a toast that goes while
    /// the toast stays.
    pub fn that_stays(mut self) -> Self {
        self.may_go = true;
        self
    }

    /// For a case about the time of a toast. It has seen the toast, and now waits until it goes by itself.
    pub fn that_goes(mut self) -> Self {
        self.may_go = true;
        self
    }

    #[track_caller]
    fn check(&self, check: &Check) {
        assert!(
            self.may_go || !waits_out_a_toast(self.locator.selector(), check, self.is_not),
            "a toast goes by itself while this waits, so it says nothing: compare `count()` with 0, which looks once, or say `that_stays()` \
             or `that_goes()`"
        );
        let not = if self.is_not { "not " } else { "" };
        count(&format!("{not}{}", name_of(check)));
        let selector = self.locator.selector();
        let limit = step_limit(Some(self.limit));
        let engine = self.locator.page().engine();
        match engine.expect(selector, check, self.is_not, limit) {
            Ok(Ok(())) => {}
            Ok(Err(unmet)) => panic!(
                "expect(locator('{selector}')) {not}{check:?} did not hold in {} ms\n\
                 waiting for locator('{selector}')\n{unmet}\nit found {}",
                limit.as_millis(),
                self.found()
            ),
            Err(error) => panic!("expect(locator('{selector}')) {not}{check:?}: {error}"),
        }
    }

    /// The elements that are there now.
    fn found(&self) -> String {
        if is_over() {
            return "nothing it could still look at, because the time was over".to_owned();
        }
        let elements = attempt(|| {
            self.locator.evaluate_all(
                "(all) => ({ count: all.length, first: all.slice(0, 3).map((one) => one.outerHTML.slice(0, 300)) })",
            )
        });
        elements.map_or_else(|failure| failure.message, |elements| elements.to_string())
    }

    #[track_caller]
    pub fn to_be_visible(&self) {
        self.check(&Check::Visible);
    }

    #[track_caller]
    pub fn to_be_hidden(&self) {
        self.check(&Check::Hidden);
    }

    #[track_caller]
    pub fn to_be_attached(&self) {
        self.check(&Check::Attached);
    }

    #[track_caller]
    pub fn to_be_enabled(&self) {
        self.check(&Check::Enabled);
    }

    #[track_caller]
    pub fn to_be_disabled(&self) {
        self.check(&Check::Disabled);
    }

    #[track_caller]
    pub fn to_be_editable(&self) {
        self.check(&Check::Editable);
    }

    #[track_caller]
    pub fn to_be_focused(&self) {
        self.check(&Check::Focused);
    }

    #[track_caller]
    pub fn to_be_empty(&self) {
        self.check(&Check::Empty);
    }

    #[track_caller]
    pub fn to_be_checked(&self) {
        self.check(&Check::Checked);
    }

    /// Any part of it is enough.
    #[track_caller]
    pub fn to_be_in_viewport(&self) {
        self.check(&Check::InViewport(0.0));
    }

    /// So much of it as `share` says, from 0 to 1.
    #[track_caller]
    pub fn to_be_in_viewport_by(&self, share: f64) {
        self.check(&Check::InViewport(share));
    }

    #[track_caller]
    pub fn to_have_count(&self, count: usize) {
        self.check(&Check::Count(count));
    }

    /// The whole text, with each stretch of spaces taken as one.
    #[track_caller]
    pub fn to_have_text(&self, text: impl Into<Text>) {
        self.check(&Check::Text(text.into()));
    }

    #[track_caller]
    pub fn to_contain_text(&self, text: impl Into<Text>) {
        self.check(&Check::ContainsText(text.into()));
    }

    /// The text of each element, in their order.
    #[track_caller]
    pub fn to_have_texts(&self, texts: &[&str]) {
        self.check(&Check::Texts(
            texts.iter().copied().map(Text::from).collect(),
        ));
    }

    /// These are in some of the elements, in this order. There can be elements between them.
    #[track_caller]
    pub fn to_contain_texts(&self, texts: &[&str]) {
        self.check(&Check::ContainsTexts(
            texts.iter().copied().map(Text::from).collect(),
        ));
    }

    #[track_caller]
    pub fn to_have_value(&self, text: impl Into<Text>) {
        self.check(&Check::Value(text.into()));
    }

    /// The whole `class`, or a pattern in it.
    #[track_caller]
    pub fn to_have_class(&self, text: impl Into<Text>) {
        self.check(&Check::Class(text.into()));
    }

    #[track_caller]
    pub fn to_have_accessible_name(&self, text: impl Into<Text>) {
        self.check(&Check::AccessibleName(text.into()));
    }

    #[track_caller]
    pub fn to_have_accessible_description(&self, text: impl Into<Text>) {
        self.check(&Check::AccessibleDescription(text.into()));
    }

    #[track_caller]
    pub fn to_have_attribute(&self, name: &str, value: impl Into<Text>) {
        self.check(&Check::Attribute(name.to_owned(), value.into()));
    }

    /// Whatever its value.
    #[track_caller]
    pub fn to_have_some_attribute(&self, name: &str) {
        self.check(&Check::SomeAttribute(name.to_owned()));
    }

    #[track_caller]
    pub fn to_have_css(&self, name: &str, value: impl Into<Text>) {
        self.check(&Check::Css(name.to_owned(), value.into()));
    }

    #[track_caller]
    pub fn to_have_js_property(&self, name: &str, value: impl Serialize) {
        let value = serde_json::to_value(value).expect("a value that JSON has");
        self.check(&Check::JsProperty(name.to_owned(), value));
    }
}

/// Whether an assertion waits until a toast is gone, or a part of one. Most go by themselves within the time that it waits, so it would hold
/// also when there was one that should never have come.
pub fn waits_out_a_toast(selector: &str, check: &Check, is_not: bool) -> bool {
    let is_gone = match check {
        Check::Hidden | Check::Count(0) => !is_not,
        Check::Texts(texts) => texts.is_empty() && !is_not,
        Check::Visible | Check::Attached => is_not,
        _ => false,
    };
    // A selector inside of another one has a backslash before each quote.
    let selector = selector.replace('\\', "").replace('\'', "\"");
    is_gone
        && [r#"data-testid="toast""#, r#"data-testid="toast-"#]
            .iter()
            .any(|toast| selector.contains(toast))
}

/// Playwright's name for it, by which the two kinds of tests are held against each other.
fn name_of(check: &Check) -> &'static str {
    match check {
        Check::Visible => "toBeVisible",
        Check::Hidden => "toBeHidden",
        Check::Attached => "toBeAttached",
        Check::Enabled => "toBeEnabled",
        Check::Disabled => "toBeDisabled",
        Check::Editable => "toBeEditable",
        Check::Empty => "toBeEmpty",
        Check::Focused => "toBeFocused",
        Check::Checked => "toBeChecked",
        Check::InViewport(_) => "toBeInViewport",
        Check::Count(_) => "toHaveCount",
        Check::Text(_) | Check::Texts(_) => "toHaveText",
        Check::ContainsText(_) | Check::ContainsTexts(_) => "toContainText",
        Check::Value(_) => "toHaveValue",
        Check::Class(_) => "toHaveClass",
        Check::Attribute(..) | Check::SomeAttribute(_) => "toHaveAttribute",
        Check::Css(..) => "toHaveCSS",
        Check::JsProperty(..) => "toHaveJSProperty",
        Check::AccessibleName(_) => "toHaveAccessibleName",
        Check::AccessibleDescription(_) => "toHaveAccessibleDescription",
    }
}

/// Reads something again and again until it is right. `read` runs at least once. What is right only after the time is not right.
pub fn poll<T, F: FnMut() -> T>(read: F) -> Poll<F> {
    Poll {
        read,
        limit: USUAL,
        pauses: PAUSES,
    }
}

#[must_use]
pub struct Poll<F> {
    read: F,
    limit: u64,
    pauses: &'static [u64],
}

impl<T: Debug, F: FnMut() -> T> Poll<F> {
    pub fn timeout(mut self, milliseconds: u64) -> Self {
        self.limit = milliseconds;
        self
    }

    pub fn pauses(mut self, pauses: &'static [u64]) -> Self {
        self.pauses = pauses;
        self
    }

    #[track_caller]
    pub fn until(mut self, is_right: impl Fn(&T) -> bool) -> T {
        count("poll");
        let end = Instant::now() + Duration::from_millis(self.limit).min(left());
        for turn in 0.. {
            let seen = uncounted(&mut self.read);
            let rest = end.saturating_duration_since(Instant::now());
            let is_right = uncounted(|| is_right(&seen));
            assert!(
                !rest.is_zero(),
                "expect.poll: {} {seen:?} after {} ms",
                if is_right { "only then" } else { "still" },
                self.limit
            );
            if is_right {
                return seen;
            }
            let pause = Duration::from_millis(self.pauses[turn.min(self.pauses.len() - 1)]);
            std::thread::sleep(pause.min(rest));
        }
        unreachable!("the loop has no end of its own")
    }

    #[track_caller]
    #[expect(
        clippy::wrong_self_convention,
        reason = "the name is Playwright's, and reading again changes what reads"
    )]
    pub fn to_be<W: Debug>(&mut self, wanted: W)
    where
        T: PartialEq<W>,
    {
        count("poll");
        let said = format!("{wanted:?}");
        let limit = self.limit;
        let mut last = None;
        let read = &mut self.read;
        let ended = Poll {
            read: || {
                let seen = read();
                let is_right = seen == wanted;
                last = Some(format!("{seen:?}"));
                is_right
            },
            limit,
            pauses: self.pauses,
        }
        .settles();
        let seen = last.unwrap_or_default();
        assert!(
            ended,
            "expect.poll: wanted {said}, and it was {seen} after {limit} ms"
        );
    }
}

impl<F: FnMut() -> bool> Poll<F> {
    /// Whether it became true in its time.
    fn settles(mut self) -> bool {
        let end = Instant::now() + Duration::from_millis(self.limit).min(left());
        for turn in 0.. {
            let is_right = uncounted(&mut self.read);
            let rest = end.saturating_duration_since(Instant::now());
            if is_right || rest.is_zero() {
                return is_right && !rest.is_zero();
            }
            let pause = Duration::from_millis(self.pauses[turn.min(self.pauses.len() - 1)]);
            std::thread::sleep(pause.min(rest));
        }
        false
    }
}

/// Does all of `part` again until none of it fails. The last failure is the one that is told.
#[track_caller]
pub fn until_it_passes(limit: u64, mut part: impl FnMut()) {
    count("toPass");
    let end = Instant::now() + Duration::from_millis(limit).min(left());
    for turn in 0.. {
        let ended = attempt(|| uncounted(&mut part));
        let rest = end.saturating_duration_since(Instant::now());
        match ended {
            Ok(()) => {
                assert!(!rest.is_zero(), "it passed only after its {limit} ms");
                return;
            }
            Err(failure) => assert!(
                !rest.is_zero(),
                "it did not pass in {limit} ms: {}",
                failure.text()
            ),
        }
        std::thread::sleep(Duration::from_millis(PAUSES[turn.min(PAUSES.len() - 1)]).min(rest));
    }
}
