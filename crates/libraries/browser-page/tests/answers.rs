//! Puts each question of `fixtures/answers.json` to this crate, and lists the answers that are not Playwright's.
//!
//! The program of the screen tests has this file too. There it always has a browser.
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use kangentic_browser_page::{
    Browser, Button, Check, Click, ContextOptions, Page, Result, Route, Text,
};
use serde_json::{Value, json};

const PAGE: &str = include_str!("../fixtures/page.html");
const SCREEN: &str = include_str!("../fixtures/screen.html");
const FRAMES: &str = include_str!("../fixtures/frames.html");
const FRAME: &str = include_str!("../fixtures/frame.html");
const LISTEN: &str = include_str!("../fixtures/listen.js");
const HEAR: &str = include_str!("../fixtures/hear.js");
const RING: &str = include_str!("../fixtures/ring.js");
const TELL_TIME: &str = include_str!("../fixtures/time.js");
const ASK: &str = include_str!("../fixtures/ask.js");
/// Where the clocks of the recording begin.
const TIME: i64 = 1_790_000_000_000;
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

fn empty_page(browser: &Browser) -> Page {
    let options = ContextOptions {
        viewport: (1000, 700),
        locale: Some("en-US".to_owned()),
        ..ContextOptions::default()
    };
    let context = browser.new_context(options).expect("a context");
    context.new_page().expect("a page")
}

fn new_page(browser: &Browser, html: &str) -> Page {
    let page = empty_page(browser);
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

/// The page with the frames, for as long as the tests run. `localhost` is another site than `127.0.0.1`.
fn frames_address() -> &'static str {
    static ADDRESS: OnceLock<String> = OnceLock::new();
    ADDRESS.get_or_init(|| {
        let server = TcpListener::bind("127.0.0.1:0").expect("a server");
        let address = server.local_addr().expect("its address");
        let far = format!("http://localhost:{}", address.port());
        let answer = |html: &str| {
            let html = html.replace("FAR", &far);
            let length = html.len();
            format!(
                "HTTP/1.1 200 OK\r\ncontent-type: text/html; charset=utf-8\r\n\
                 content-length: {length}\r\nconnection: close\r\n\r\n{html}"
            )
        };
        let (host, frame) = (answer(FRAMES), answer(FRAME));
        std::thread::spawn(move || {
            for mut asked in server.incoming().flatten() {
                let (host, frame) = (host.clone(), frame.clone());
                // A browser opens some connections before it knows what to ask.
                std::thread::spawn(move || {
                    let mut words = [0; 2048];
                    let count = asked.read(&mut words).unwrap_or_default();
                    let is_frame = words[..count].starts_with(b"GET /frame.html");
                    // One that asked nothing may have gone.
                    let _ = asked.write_all(if is_frame { &frame } else { &host }.as_bytes());
                });
            }
        });
        format!("http://{address}/")
    })
}

fn page_with_frames(browser: &Browser) -> Page {
    let page = empty_page(browser);
    page.goto(frames_address(), WHOLE).expect("the page");
    let late = "#late >> internal:control=enter-frame >> #who";
    page.expect(late, &Check::Text(Text::from("late")), false, WHOLE)
        .expect("a look")
        .expect("the frame that comes late");
    page
}

/// Asks all rows of a kind on some pages at once. `ask` says what differs, if anything.
fn compare(
    rows: &[Value],
    open: impl Fn() -> Page + Sync,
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
                    let mut page = open();
                    while let Some(row) = rows.get(next.fetch_add(1, Ordering::Relaxed)) {
                        if let Some(words) = ask(&page, row) {
                            wrong.push(words);
                        }
                        if is_fresh {
                            page.close().expect("a page that closes");
                            page = open();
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
    let texts = || {
        let texts = ask["texts"].as_array().expect("texts");
        texts.iter().map(|text| Text::Words(words(text))).collect()
    };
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
        "texts" => Check::Texts(texts()),
        "contains-texts" => Check::ContainsTexts(texts()),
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
        // Playwright's assertion fails with the same words, and never holds.
        Err(error) if error.to_string().contains("<iframe> was expected") => {
            (false, error.to_string())
        }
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
    compare(
        answers("found"),
        || new_page(browser, PAGE),
        false,
        |page, row| {
            let tell = "(all) => all.map((element) => element.id || `${element.localName}:${(element.textContent ?? '').trim().slice(0, 30)}`)";
            let selector = row["selector"].as_str().expect("a selector");
            match page.eval_on_selector_all(selector, tell) {
                Ok(got) => differs(&row["selector"], &row["found"], &got, ""),
                Err(error) => Some(format!("{selector}: {error}")),
            }
        },
    );
}

pub fn names_and_describes(browser: &Browser) {
    compare(
        answers("names"),
        || new_page(browser, PAGE),
        false,
        |page, row| {
            let id = row["id"].as_str().expect("an id");
            names(page, &format!("#{id}"), row)
        },
    );
}

pub fn names_a_whole_screen(browser: &Browser) {
    compare(
        answers("screen"),
        || new_page(browser, SCREEN),
        false,
        |page, row| names(page, &format!("{CONTROLS} >> nth={}", row["at"]), row),
    );
}

/// One of `parts` parts of all checks, so that each part is a case of its own.
pub fn checks(browser: &Browser, part: usize, parts: usize) {
    let rows = answers("checks").iter().skip(part).step_by(parts);
    let rows: Vec<Value> = rows.cloned().collect();
    compare(&rows, || new_page(browser, PAGE), false, holds);
}

/// The same inside of frames, of the page's own site and of another one.
pub fn checks_in_frames(browser: &Browser) {
    let rows = answers("inFrames");
    compare(rows, || page_with_frames(browser), false, holds);
}

pub fn acts_in_frames(browser: &Browser) {
    let open = || page_with_frames(browser);
    compare(answers("touches"), open, true, |page, row| {
        let selector = row["selector"].as_str().expect("a selector");
        let limit = if row["ends"].is_null() { SOME } else { LONG };
        let right = Click {
            button: Button::Right,
            ..Click::default()
        };
        let done = match row["does"].as_str() {
            Some("click") => page.click(selector, Click::default(), limit),
            Some("right") => page.click(selector, right, limit),
            Some("hover") => page.hover(selector, limit),
            Some("fill") => page.fill(selector, "some words", limit),
            Some("press") => page.press(selector, "a", limit),
            other => panic!("nothing is called {other:?}"),
        };
        let what = json!([row["selector"], row["does"]]);
        let (got, why) = match done {
            Ok(()) => {
                let told = row["told"].as_str().expect("a selector");
                let tell = "(told) => [told.textContent, told.dataset.moved ?? null, window.location.search]";
                let answer = page.eval_on_selector(told, tell, &Value::Null, LONG);
                let mut answer = answer.expect("what it heard");
                let search = page.eval_on_selector_all(told, "() => window.location.search");
                let heard = answer.as_array_mut().expect("a list");
                heard.push(search.expect("the address of the frame"));
                let place = |selector: &str| {
                    let area = page.bounding_box(selector, LONG).expect("an answer");
                    area.expect("a place on the page")
                };
                let (frame, _) = told
                    .rsplit_once(" >> internal:control=enter-frame")
                    .expect("a frame");
                let (own, frame) = (place(told), place(frame));
                // The recording has whole numbers, and a place is a few pixels from its frame.
                heard.push(json!((own.x - frame.x).round() as i64));
                heard.push(json!((own.y - frame.y).round() as i64));
                (answer, String::new())
            }
            Err(error) => (Value::Null, error.to_string()),
        };
        differs(&what, &row["ends"], &got, &why)
    });
}

pub fn tells_the_focus(browser: &Browser) {
    compare(
        answers("focused"),
        || new_page(browser, PAGE),
        false,
        |page, row| {
            let selector = row["focus"].as_str().expect("an element");
            let focus = "(element) => { document.activeElement?.blur(); element.focus(); }";
            page.eval_on_selector(selector, focus, &Value::Null, LONG)
                .expect("the focus");
            holds(page, row)
        },
    );
}

pub fn clicks(browser: &Browser) {
    compare(
        answers("presses"),
        || new_page(browser, PAGE),
        true,
        |page, row| {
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
        },
    );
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

fn ends(page: &Page, what: &Value, wanted: &Value, done: Result<()>, tell: &str) -> Option<String> {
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
    compare(
        answers("fills"),
        || new_page(browser, PAGE),
        true,
        |page, row| {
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
        },
    );
}

fn steps(row: &Value) -> impl Iterator<Item = &str> {
    let steps = row["steps"].as_array().expect("steps");
    steps
        .iter()
        .map(|step| step.as_str().expect("the words of a step"))
}

fn timed(page: &Page, row: &Value) -> Value {
    let clock = page.clock();
    let read = |function: &str| {
        page.evaluate(function, &Value::Null, LONG)
            .expect("an answer of the page")
    };
    let mut told = Vec::new();
    for step in steps(row) {
        let (does, given) = step.split_once(' ').unwrap_or((step, ""));
        let ticks = given.parse().unwrap_or_default();
        let done = match does {
            "install" => clock.install(
                TIME + ticks,
                read("() => Date.now()").as_i64().expect("a date"),
            ),
            "pause_at" => clock.pause_at(TIME + ticks),
            "resume" => clock.resume(),
            "run_for" => clock.run_for(ticks),
            "fast_forward" => clock.fast_forward(ticks),
            "load" => page.goto("data:text/html,<title>there</title>", LONG),
            "ring" => page
                .evaluate(&format!("() => {{ {RING} }}"), &Value::Null, LONG)
                .map(drop),
            "click" => page.click("#plain", Click::default(), LONG),
            "tell" => {
                told.push(read(&format!("() => (\n{TELL_TIME})")));
                Ok(())
            }
            "date" => {
                told.push(read("() => new Date().toISOString()"));
                Ok(())
            }
            "goes" | "stands" => {
                let now = || read("() => Date.now()").as_i64();
                let before = now();
                std::thread::sleep(Duration::from_millis(300));
                told.push(json!([step, now() > before]));
                Ok(())
            }
            other => panic!("nothing is called {other}"),
        };
        if done.is_err() {
            told.push(json!(format!("{step} is refused")));
        }
    }
    json!(told)
}

/// The date, the timers and the frames of a page whose clock a test moves.
pub fn tells_the_time(browser: &Browser) {
    compare(
        answers("clocks"),
        || new_page(browser, PAGE),
        true,
        |page, row| differs(&row["steps"], &row["ends"], &timed(page, row), ""),
    );
}

/// A server that says its own path to whoever asks, for as long as the tests run.
fn serve() -> String {
    let server = TcpListener::bind("127.0.0.1:0").expect("a server");
    let address = server.local_addr().expect("its address");
    std::thread::spawn(move || {
        let kept = Arc::new(AtomicUsize::new(0));
        for mut asked in server.incoming().flatten() {
            let kept = Arc::clone(&kept);
            std::thread::spawn(move || {
                let mut head = [0; 4096];
                let length = asked.read(&mut head).unwrap_or_default();
                let head = String::from_utf8_lossy(&head[..length]);
                let mut words = head.split(' ');
                let (method, path) = (words.next(), words.next());
                let (method, path) = (method.unwrap_or_default(), path.unwrap_or_default());
                let (how_long, time) = if path == "/kept" {
                    let time = kept.fetch_add(1, Ordering::Relaxed) + 1;
                    ("max-age=600", format!(" for the time {time}"))
                } else {
                    ("no-store", String::new())
                };
                let answer = if path == "/moved" {
                    "HTTP/1.1 302 Found\r\nlocation: /there\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".to_owned()
                } else {
                    let body = format!("server {method} {path}{time}");
                    let length = body.len();
                    format!(
                        "HTTP/1.1 200 OK\r\ncontent-type: text/html\r\ncache-control: {how_long}\r\ncontent-length: {length}\r\nconnection: close\r\n\r\n{body}"
                    )
                };
                // A browser that no longer listens is no failure of a server.
                let _ = asked.write_all(answer.as_bytes());
            });
        }
    });
    format!("http://{address}")
}

/// The next request that is held back, once there is one.
fn next_held(held: &Mutex<Vec<Route>>) -> Route {
    let end = Instant::now() + LONG;
    loop {
        let next = held.lock().unwrap_or_else(PoisonError::into_inner).pop();
        if let Some(route) = next {
            return route;
        }
        assert!(Instant::now() < end, "nothing was held back");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn asked(page: &Page, address: &str, row: &Value) -> Result<Value> {
    let mut told = Vec::new();
    let mut routes = Vec::new();
    let held: Arc<Mutex<Vec<Route>>> = Arc::default();
    let heard: Arc<Mutex<Vec<String>>> = Arc::default();
    page.goto(&format!("{address}/start"), LONG)?;
    page.evaluate(&format!("() => {{ {ASK} }}"), &Value::Null, LONG)?;
    let (ear, start) = (Arc::clone(&heard), address.to_owned());
    page.on_request(move |request| {
        let path = request.url.replace(&start, "");
        ear.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(format!("{} {path} {}", request.method, request.kind));
    })?;
    let answer_of = "(path) => window.answers[path]";
    for step in steps(row) {
        let words: Vec<&str> = step.splitn(5, ' ').collect();
        let place = words.get(1).copied().unwrap_or_default();
        let wanted = format!("{address}{place}");
        let mut route = |handler: Box<dyn Fn(Route) + Send + Sync>| {
            let wanted = wanted.clone();
            page.route(move |request| request.url == wanted, handler)
                .map(|id| routes.push(id))
        };
        match words[0] {
            "fulfill" => {
                let status = words[2].parse().expect("a status");
                let (kind, body) = (words[3].to_owned(), words[4].to_owned());
                route(Box::new(move |route| {
                    let done = route.fulfill(status, &kind, body.as_bytes());
                    done.expect("an answer that is taken");
                }))?;
            }
            "abort" => route(Box::new(|route| route.abort().expect("a failure")))?,
            "hold" => {
                let held = Arc::clone(&held);
                route(Box::new(move |route| {
                    held.lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push(route);
                }))?;
            }
            "unroute" => page.unroute(routes.pop().expect("a route"))?,
            "unroute_first" => page.unroute(routes.remove(0))?,
            "held" | "waits" => {
                let route = next_held(&held);
                held.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(route);
                if words[0] == "waits" {
                    let look = format!("(path) => ({answer_of})(path) ?? 'nothing yet'");
                    told.push(page.evaluate(&look, &json!(place), LONG)?);
                }
            }
            "continue" => next_held(&held).continue_()?,
            "refuse" => next_held(&held).abort()?,
            "load" => page.goto(&wanted, LONG)?,
            "ask" | "post" => {
                let method = if words[0] == "post" { "POST" } else { "GET" };
                let ask = format!("(path) => {{ window.ask(path, {{ method: '{method}' }}); }}");
                page.evaluate(&ask, &json!(step.split_once(' ').map(|two| two.1)), LONG)?;
            }
            "tell" if place == "page" => {
                let look = "() => [document.title, window.ran ?? null]";
                told.push(page.evaluate(look, &Value::Null, LONG)?);
            }
            "tell" => {
                page.wait_for_function(answer_of, &json!(place), LONG)?;
                told.push(page.evaluate(answer_of, &json!(place), LONG)?);
            }
            "heard" => {
                page.hear_out(LONG)?;
                let mut lines =
                    std::mem::take(&mut *heard.lock().unwrap_or_else(PoisonError::into_inner));
                lines.sort();
                told.push(json!(lines));
            }
            other => panic!("nothing is called {other}"),
        }
    }
    Ok(json!(told))
}

/// Who answers a request, and what is heard of it.
pub fn answers_in_place_of_a_server(browser: &Browser) {
    let address = serve();
    compare(
        answers("requests"),
        || new_page(browser, PAGE),
        true,
        |page, row| match asked(page, &address, row) {
            Ok(got) => differs(&row["steps"], &row["ends"], &got, ""),
            Err(error) => Some(format!("{}: {error}", row["steps"])),
        },
    );
}
