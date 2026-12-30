//! Puts each question of `fixtures/answers.json` to this crate, and lists the answers that are not Playwright's.
//!
//! The program of the screen tests has this file too. There it always has a browser.
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use kangentic_browser_page::{Browser, Button, Check, Click, ContextOptions, Page, Text};
use serde_json::{Value, json};

const PAGE: &str = include_str!("../fixtures/page.html");
const SCREEN: &str = include_str!("../fixtures/screen.html");
const LISTEN: &str = include_str!("../fixtures/listen.js");
const HEAR: &str = include_str!("../fixtures/hear.js");
const CONTROLS: &str = "button, input, a[href], [role], [aria-label], [aria-describedby]";
/// For what comes to hold. A busy computer needs some of it.
const LONG: Duration = Duration::from_secs(5);
/// For a page that has just been opened. The first frame of a new browser can take seconds on a busy computer.
const WHOLE: Duration = Duration::from_secs(30);
/// For what never holds. One look is enough, and the second one is for nothing.
const SHORT: Duration = Duration::from_millis(30);
/// For an action that never comes off. It takes some looks to be sure.
const SOME: Duration = Duration::from_millis(700);
const PAGES: usize = 6;

fn answers(kind: &str) -> &'static [Value] {
    static ANSWERS: OnceLock<Value> = OnceLock::new();
    let all = ANSWERS.get_or_init(|| {
        serde_json::from_str(include_str!("../fixtures/answers.json")).expect("the answers")
    });
    all[kind].as_array().expect("a list of answers")
}

fn new_page(browser: &Browser, html: &str) -> Page {
    let options = ContextOptions {
        viewport: (1000, 700),
        locale: Some("en-US".to_owned()),
        ..ContextOptions::default()
    };
    let context = browser.new_context(options).expect("a context");
    let page = context.new_page().expect("a page");
    page.set_content(html).expect("the page's own text");
    // What moves stands still in its first frames, and a click then is no mistake.
    let begun = "async () => {
      await Promise.all(document.getAnimations().map((animation) => animation.ready));
      for (let frame = 0; frame < 2; frame += 1) await new Promise(requestAnimationFrame);
    }";
    page.evaluate(begun, &Value::Null, WHOLE)
        .expect("the first frames");
    page
}

/// Asks all rows of a kind on some pages at once. `ask` says what differs, if anything.
fn compare(
    browser: &Browser,
    rows: &[Value],
    html: &str,
    is_fresh: bool,
    ask: impl Fn(&Page, &Value) -> Option<String> + Sync,
) {
    assert!(!rows.is_empty(), "there are no questions of this kind");
    let next = AtomicUsize::new(0);
    let mut wrong: Vec<String> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..PAGES.min(rows.len()))
            .map(|_| {
                scope.spawn(|| {
                    let mut wrong = Vec::new();
                    let mut page = new_page(browser, html);
                    while let Some(row) = rows.get(next.fetch_add(1, Ordering::Relaxed)) {
                        if let Some(words) = ask(&page, row) {
                            wrong.push(words);
                        }
                        if is_fresh {
                            page.close().expect("a page that closes");
                            page = new_page(browser, html);
                        }
                    }
                    page.close().expect("a page that closes");
                    wrong
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|worker| worker.join().expect("a worker"))
            .collect()
    });
    wrong.sort();
    // A log on GitHub shows the first line only, so that one names a question.
    let first = wrong.first().and_then(|words| words.lines().next());
    assert!(
        wrong.is_empty(),
        "{} of {} answers are not Playwright's, such as {}:\n{}",
        wrong.len(),
        rows.len(),
        first.unwrap_or_default(),
        wrong.join("\n")
    );
}

fn text(ask: &Value) -> Text {
    match &ask["text"] {
        Value::Object(pattern) => Text::Pattern {
            source: words(&pattern["source"]),
            flags: words(&pattern["flags"]),
        },
        text => Text::Words(words(text)),
    }
}

fn words(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

fn check(ask: &Value) -> Check {
    let name = || words(&ask["name"]);
    match ask["to"].as_str().expect("a kind of check") {
        "visible" => Check::Visible,
        "hidden" => Check::Hidden,
        "attached" => Check::Attached,
        "enabled" => Check::Enabled,
        "disabled" => Check::Disabled,
        "editable" => Check::Editable,
        "empty" => Check::Empty,
        "focused" => Check::Focused,
        "checked" => Check::Checked,
        "in-viewport" => Check::InViewport(ask["value"].as_f64().unwrap_or_default()),
        "text" => Check::Text(text(ask)),
        "contains" => Check::ContainsText(text(ask)),
        "texts" => {
            let texts = ask["texts"].as_array().expect("texts");
            Check::Texts(texts.iter().map(|text| Text::Words(words(text))).collect())
        }
        "count" => {
            let count = ask["value"].as_u64().expect("a count");
            Check::Count(usize::try_from(count).expect("a small count"))
        }
        "value" => Check::Value(text(ask)),
        "class" => Check::Class(text(ask)),
        "attribute" => Check::Attribute(name(), text(ask)),
        "some-attribute" => Check::SomeAttribute(name()),
        "css" => Check::Css(name(), text(ask)),
        "property" => Check::JsProperty(name(), ask["value"].clone()),
        "name" => Check::AccessibleName(text(ask)),
        "description" => Check::AccessibleDescription(text(ask)),
        other => panic!("no check is called {other}"),
    }
}

fn differs(what: &Value, wanted: &Value, got: &Value, why: &str) -> Option<String> {
    (wanted != got).then(|| format!("{what}\n   wanted {wanted}\n   got    {got} {why}"))
}

fn holds(page: &Page, row: &Value) -> Option<String> {
    let wanted = row["holds"] == true;
    let selector = row["selector"].as_str().expect("a selector");
    let look = |limit| page.expect(selector, &check(row), row["not"] == true, limit);
    let mut answer = look(if wanted { LONG } else { SHORT });
    if answer.is_err() {
        answer = look(LONG);
    }
    let (got, why) = match answer {
        Ok(Ok(())) => (true, String::new()),
        Ok(Err(unmet)) => (false, unmet.to_string()),
        Err(error) => return Some(format!("{row}: {error}")),
    };
    differs(row, &json!(wanted), &json!(got), &why)
}

/// The name and the description of an element, as an assertion that cannot hold tells them.
fn said(page: &Page, selector: &str) -> (Value, Value) {
    let of = |check: fn(Text) -> Check| {
        let check = check(Text::from("no element has this"));
        match page.expect(selector, &check, true, LONG) {
            Ok(Ok(())) => match page.expect(selector, &check, false, SHORT) {
                Ok(Err(unmet)) => unmet.found,
                other => json!(format!("{other:?}")),
            },
            other => json!(format!("{other:?}")),
        }
    };
    (of(Check::AccessibleName), of(Check::AccessibleDescription))
}

fn names(page: &Page, selector: &str, row: &Value) -> Option<String> {
    let (name, description) = said(page, selector);
    let wanted = json!([row["name"], row["description"]]);
    differs(&json!(selector), &wanted, &json!([name, description]), "")
}

/// Which elements each selector finds, and in which order.
pub fn finds(browser: &Browser) {
    compare(browser, answers("found"), PAGE, false, |page, row| {
        let tell = "(all) => all.map((element) => element.id || `${element.localName}:${(element.textContent ?? '').trim().slice(0, 30)}`)";
        let selector = row["selector"].as_str().expect("a selector");
        match page.eval_on_selector_all(selector, tell) {
            Ok(got) => differs(&row["selector"], &row["found"], &got, ""),
            Err(error) => Some(format!("{selector}: {error}")),
        }
    });
}

pub fn names_and_describes(browser: &Browser) {
    compare(browser, answers("names"), PAGE, false, |page, row| {
        let id = row["id"].as_str().expect("an id");
        names(page, &format!("#{id}"), row)
    });
}

pub fn names_a_whole_screen(browser: &Browser) {
    compare(browser, answers("screen"), SCREEN, false, |page, row| {
        names(page, &format!("{CONTROLS} >> nth={}", row["at"]), row)
    });
}

/// One of `parts` parts of all checks, so that each part is a case of its own.
pub fn checks(browser: &Browser, part: usize, parts: usize) {
    let rows = answers("checks").iter().skip(part).step_by(parts);
    let rows: Vec<Value> = rows.cloned().collect();
    compare(browser, &rows, PAGE, false, holds);
}

pub fn tells_the_focus(browser: &Browser) {
    compare(browser, answers("focused"), PAGE, false, |page, row| {
        let selector = row["focus"].as_str().expect("an element");
        let focus = "(element) => { document.activeElement?.blur(); element.focus(); }";
        page.eval_on_selector(selector, focus, &Value::Null, LONG)
            .expect("the focus");
        holds(page, row)
    });
}

pub fn clicks(browser: &Browser) {
    compare(browser, answers("presses"), PAGE, true, |page, row| {
        page.evaluate(&format!("() => {{ {LISTEN} }}"), &Value::Null, LONG)
            .expect("the listener");
        let selector = row["selector"].as_str().expect("a selector");
        let limit = if row["ends"].is_null() { SOME } else { LONG };
        let mut how = Click::default();
        match row["does"].as_str() {
            Some("right") => how.button = Button::Right,
            Some("double") => how.count = 2,
            Some("force") => how.force = true,
            Some("place") => {
                let at = row["at"].as_f64().expect("a place");
                how.position = Some((at, at));
            }
            Some("click" | "hover") => {}
            other => panic!("nothing is called {other:?}"),
        }
        let done = match row["does"].as_str() {
            Some("hover") => page.hover(selector, limit),
            _ => page.click(selector, how, limit),
        };
        let what = json!([row["selector"], row["does"]]);
        ends(page, &what, &row["ends"], done, "() => window.told()")
    });
}

/// What a page tells of a click, without what its fonts decide: how far it had scrolled, and the place inside an element. The answers were
/// recorded on Windows, so only there these count.
fn without_places(mut told: Value) -> Value {
    if cfg!(windows) {
        return told;
    }
    let has_places = told
        .as_object_mut()
        .is_some_and(|told| told.remove("scrolled").is_some());
    if has_places && let Some(heard) = told["heard"].as_array_mut() {
        for event in heard.iter_mut().filter_map(Value::as_array_mut) {
            event.truncate(4);
        }
    }
    told
}

/// The recorded answer as this system gives it. Chromium shows the menu of a right click when the button goes up on Windows, and when it
/// goes down on the others.
fn as_here(recorded: &Value) -> Value {
    let mut told = without_places(recorded.clone());
    if cfg!(windows) {
        return told;
    }
    if let Some(heard) = told.get_mut("heard").and_then(Value::as_array_mut)
        && let Some(up) = heard
            .windows(2)
            .position(|two| two[0][0] == "mouseup" && two[1][0] == "contextmenu")
    {
        heard.swap(up, up + 1);
    }
    told
}

fn ends(
    page: &Page,
    what: &Value,
    wanted: &Value,
    done: kangentic_browser_page::Result<()>,
    tell: &str,
) -> Option<String> {
    let (got, why) = match done {
        Ok(()) => (
            page.evaluate(tell, &Value::Null, LONG)
                .expect("what it heard"),
            String::new(),
        ),
        Err(error) => {
            // It must be the element that could not be used, and not a page that is no longer there.
            if let Err(gone) = page.evaluate("() => 1", &Value::Null, LONG) {
                return Some(format!("{what}: {error}, and the page says {gone}"));
            }
            (Value::Null, error.to_string())
        }
    };
    differs(what, &as_here(wanted), &without_places(got), &why)
}

pub fn fills_and_types(browser: &Browser) {
    compare(browser, answers("fills"), PAGE, true, |page, row| {
        page.evaluate(&format!("() => {{ {HEAR} }}"), &Value::Null, LONG)
            .expect("the listener");
        let selector = row["selector"].as_str().expect("a selector");
        let text = row["text"].as_str().expect("a text");
        let limit = if row["ends"].is_null() { SOME } else { LONG };
        let keys = || {
            page.focus(selector, limit)?;
            text.split(' ')
                .try_for_each(|key| match (key.get(..1), key.get(1..)) {
                    (Some("+"), Some(key)) => page.key_down(key),
                    (Some("-"), Some(key)) => page.key_up(key),
                    _ => page.keyboard_press(key),
                })
        };
        let done = match row["does"].as_str() {
            Some("fill") => page.fill(selector, text, limit),
            Some("press") => page.press(selector, text, limit),
            Some("type") => page.press_sequentially(selector, text, limit),
            Some("check") => page.set_checked(selector, true, limit),
            Some("uncheck") => page.set_checked(selector, false, limit),
            Some("select") => page.select_option(selector, text, limit),
            Some("keys") => keys(),
            other => panic!("nothing is called {other:?}"),
        };
        let what = json!([row["selector"], row["does"], text]);
        ends(page, &what, &row["ends"], done, "() => window.written()")
    });
}
