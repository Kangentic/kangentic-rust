//! What no question of the recording asks: a page as a whole, its console, its mouse, and how a step ends that cannot be done.
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use kangentic_browser_page::{
    Area, Browser, Button, Check, Click, ContextOptions, Error, Launch, Media, Page, Route, Text,
};
use serde_json::{Value, json};

const LONG: Duration = Duration::from_secs(5);
const SHORT: Duration = Duration::from_millis(300);

fn open(browser: &Browser, html: &str) -> Page {
    let context = browser
        .new_context(ContextOptions::default())
        .expect("a context");
    let page = context.new_page().expect("a page");
    page.set_content(html).expect("the page's own text");
    page
}

fn read(page: &Page, function: &str) -> Value {
    page.evaluate(function, &Value::Null, LONG)
        .expect("an answer of the page")
}

/// The address of a page with nothing on it, for as long as the tests run.
fn empty_page() -> String {
    let server = TcpListener::bind("127.0.0.1:0").expect("a server");
    let address = server.local_addr().expect("its address");
    std::thread::spawn(move || {
        for mut asked in server.incoming().flatten() {
            let _ = asked.read(&mut [0; 2048]);
            let _ = asked.write_all(b"HTTP/1.1 200 OK\r\ncontent-type: text/html\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
        }
    });
    format!("http://{address}/")
}

/// Collects what a listener hears.
fn ears() -> (Arc<Mutex<Vec<String>>>, impl Fn(String) + Send + 'static) {
    let heard = Arc::new(Mutex::new(Vec::new()));
    let ear = Arc::clone(&heard);
    let hear = move |words| {
        ear.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(words)
    };
    (heard, hear)
}

fn wait_for(heard: &Mutex<Vec<String>>, count: usize) -> Vec<String> {
    let end = Instant::now() + LONG;
    loop {
        let words = heard.lock().unwrap_or_else(PoisonError::into_inner).clone();
        if words.len() >= count || Instant::now() > end {
            return words;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A page that is busy answers late. A look into a frame has to wait for it as long as it was told to.
pub fn a_busy_page_shows_what_is_in_its_frame(browser: &Browser) {
    let page = open(browser, "<iframe srcdoc='<p>inside</p>'></iframe>");
    let inside = "css=iframe >> internal:control=enter-frame >> css=p";
    let look = |words: &str| page.expect(inside, &Check::Text(Text::from(words)), false, LONG);
    look("inside").expect("a look").expect("the text");
    // Another frame makes what is known of the frames old, and then the page has no time for a second.
    read(
        &page,
        "() => {
          const frame = document.createElement('iframe');
          frame.srcdoc = '<p>later</p>';
          document.querySelector('iframe').replaceWith(frame);
          setTimeout(() => { const end = Date.now() + 1000; while (Date.now() < end); }, 0);
        }",
    );
    look("later")
        .expect("a look that waits")
        .expect("the new text");
}

/// An animation moves on only when a frame is drawn. A page that is busy draws few, so two looks between two frames see the same place.
pub fn a_moving_element_never_stands_still_on_a_busy_page(browser: &Browser) {
    let page = open(
        browser,
        "<style>@keyframes along { to { transform: translateX(300px); } }</style>
             <button style='animation: along 3s linear infinite'>moving</button>",
    );
    // An animation stands still in its first frames.
    let busy = "async () => {
          const { left } = document.querySelector('button').getBoundingClientRect();
          while (document.querySelector('button').getBoundingClientRect().left === left) await new Promise(requestAnimationFrame);
          const work = () => {
            const end = performance.now() + 330;
            while (performance.now() < end);
            setTimeout(work, 0);
          };
          setTimeout(work, 0);
        }";
    read(&page, busy);
    let limit = Duration::from_secs(6);
    let clicked = page.click("css=button", Click::default(), limit);
    assert!(clicked.is_err(), "it was clicked while it moved");
}

pub fn a_value_that_is_undefined_is_not_in_the_answer(browser: &Browser) {
    let page = open(browser, "<p>text</p>");
    let function = "() => ({ gone: undefined, none: null, kept: { gone: undefined, one: 1 }, list: [undefined, { gone: undefined }] })";
    assert_eq!(
        read(&page, function),
        json!({ "none": null, "kept": { "one": 1 }, "list": [null, {}] })
    );
    assert_eq!(read(&page, "() => undefined"), Value::Null);
    // A small number that was rounded can be zero with a sign.
    let rounded = "() => ({ gap: Math.round(-0.2), list: [-0] })";
    assert_eq!(read(&page, rounded), json!({ "gap": 0, "list": [0] }));
    let of_element = "(element) => ({ gone: undefined, tag: element.localName })";
    let answer = page.eval_on_selector("css=p", of_element, &Value::Null, LONG);
    assert_eq!(answer.expect("an answer"), json!({ "tag": "p" }));
    // Who asks a list of elements reads the same.
    let of_list = "() => ({ there: null, gone: undefined })";
    let answer = page.eval_on_selector_all("css=p", of_list);
    assert_eq!(answer.expect("an answer"), json!({ "there": null }));
}

pub fn tells_what_the_page_says_and_what_it_did_not_catch(browser: &Browser) {
    let page = open(browser, "<p>text</p>");
    let (lines, hear) = ears();
    page.on_console(move |kind, words| hear(format!("{kind}: {words}")))
        .expect("the ears");
    let (errors, hear) = ears();
    page.on_page_error(move |words| hear(words.to_owned()))
        .expect("the ears");
    read(
        &page,
        "() => {
              console.log('one', 2, true, null, undefined, -0, { a: 1 });
              console.error('wrong');
              setTimeout(() => { throw new TypeError('nobody caught it'); });
            }",
    );
    let said = wait_for(&lines, 2);
    assert_eq!(
        said,
        ["log: one 2 true null undefined -0 Object", "error: wrong"]
    );
    // Chromium has only these words for a script without an address.
    let wanted = "Uncaught TypeError: nobody caught it";
    assert_eq!(wait_for(&errors, 1), [wanted]);
    // Without waiting for a line, all of them are there once the page was heard out.
    lines.lock().unwrap_or_else(PoisonError::into_inner).clear();
    read(
        &page,
        "() => { for (let count = 0; count < 500; count += 1) console.log(count); }",
    );
    page.hear_out(LONG).expect("all it said");
    let said = lines.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let wanted: Vec<String> = (0..500).map(|count| format!("log: {count}")).collect();
    assert_eq!(said, wanted);
    page.goto(
            "data:text/html,<script>throw new TypeError('its own')</script><script>throw 'only words'</script>",
            LONG,
        )
        .expect("the page");
    assert_eq!(
        wait_for(&errors, 3).split_off(1),
        ["TypeError: its own", "only words"]
    );
}

/// Such a frame runs in a process of its own, and the browser tells of it apart from the page.
pub fn hears_a_frame_of_another_site(browser: &Browser) {
    let server = TcpListener::bind("127.0.0.1:0").expect("a server");
    let address = server.local_addr().expect("its address");
    let far = format!("http://localhost:{}", address.port());
    std::thread::spawn(move || {
        for mut asked in server.incoming().flatten() {
            let mut request = [0; 2048];
            let length = asked.read(&mut request).unwrap_or(0);
            let request = String::from_utf8_lossy(&request[..length]).into_owned();
            let (status, body) = match request.split(' ').nth(1) {
                Some("/") => ("200 OK", format!("<iframe src='{far}/frame'></iframe>")),
                Some("/frame") => (
                    "200 OK",
                    "<script>console.error('from the frame'); setTimeout(() => { throw new Error('not caught there'); });</script><img src='/missing'>".to_owned(),
                ),
                _ => ("404 Not Found", String::new()),
            };
            let answer = format!(
                "HTTP/1.1 {status}\r\ncontent-type: text/html\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = asked.write_all(answer.as_bytes());
        }
    });
    let page = open(browser, "");
    let (errors, hear) = ears();
    page.on_page_error(move |words| hear(words.to_owned()))
        .expect("the ears");
    let (lines, hear) = ears();
    page.on_console(move |kind, words| hear(format!("{kind}: {words}")))
        .expect("the ears");
    // Those that listen from the start hear it, and so does one that comes when the frame is there.
    page.goto(&format!("http://{address}/"), LONG)
        .expect("the page");
    let wanted = [
        "error: Failed to load resource: the server responded with a status of 404 (Not Found)",
        "error: from the frame",
    ];
    let mut said = wait_for(&lines, wanted.len());
    said.sort();
    assert_eq!(said, wanted);
    assert_eq!(wait_for(&errors, 1), ["Error: not caught there"]);
    let (late, hear) = ears();
    page.on_console(move |_, words| hear(words.to_owned()))
        .expect("the ears");
    page.eval_on_selector(
        "css=iframe >> internal:control=enter-frame >> css=img",
        "() => console.log('later')",
        &Value::Null,
        LONG,
    )
    .expect("a word from the frame");
    assert_eq!(wait_for(&late, 1), ["later"]);
}

/// A page that closes right after its last words, and a listener that is still at the first of them.
pub fn a_page_that_has_gone_is_heard_to_its_end(browser: &Browser) {
    let page = open(browser, "");
    let (lines, hear) = ears();
    page.on_console(move |_, words| {
        std::thread::sleep(Duration::from_millis(5));
        hear(words.to_owned());
    })
    .expect("the ears");
    read(
        &page,
        "() => { for (let count = 0; count < 50; count += 1) console.log(count); }",
    );
    page.close().expect("a page that closes");
    page.hear_out(SHORT).expect_err("nobody is there to ask");
    drop(page);
    assert_eq!(wait_for(&lines, 50).len(), 50);
}

/// The browser tells every page when another one closes. That must not hold up a page that starts to listen at that moment.
pub fn a_page_listens_while_others_close(browser: &Browser) {
    let is_over = AtomicBool::new(false);
    let listened: Result<(), Error> = std::thread::scope(|scope| {
        for _ in 0..3 {
            scope.spawn(|| {
                while !is_over.load(Ordering::Relaxed) {
                    open(browser, "").close().expect("a page that closes");
                }
            });
        }
        // No `open`, because it panics when a page does not come, and then the others would go on for ever.
        let listened = (0..40).try_for_each(|_| {
            let context = browser.new_context(ContextOptions::default())?;
            context.new_page()?.on_console(|_, _| {})
        });
        is_over.store(true, Ordering::Relaxed);
        listened
    });
    listened.expect("the ears of each page");
}

/// The frames that the browser draws come as events, and the next one only when the last was answered.
pub fn hears_the_events_of_the_protocol(browser: &Browser) {
    let page = open(
        browser,
        "<style>@keyframes along { to { transform: translateX(300px); } }</style>
             <p style='animation: along 3s linear infinite'>moving</p>",
    );
    let (names, hear) = ears();
    let (sender, frames) = std::sync::mpsc::channel();
    page.on_event(&["Page.screencastFrame"], move |name, event| {
        hear(name.to_owned());
        // The last ones come when nobody waits any more.
        let _ = sender.send(event["sessionId"].clone());
    });
    page.send("Page.startScreencast", json!({ "format": "jpeg" }))
        .expect("the first frame");
    for _ in 0..3 {
        let session = frames.recv_timeout(LONG).expect("a frame");
        let heard = json!({ "sessionId": session });
        page.send("Page.screencastFrameAck", heard)
            .expect("the next frame");
    }
    let names = names.lock().unwrap_or_else(PoisonError::into_inner);
    assert!(
        names.iter().all(|name| name == "Page.screencastFrame"),
        "{names:?}"
    );
}

pub fn hears_what_the_page_asks_for(browser: &Browser) {
    let address = empty_page();
    let page = open(browser, "");
    let (asked, hear) = ears();
    page.on_request(move |request| hear(request.url.clone()))
        .expect("the ears");
    page.goto(&address, LONG).expect("the page");
    read(
        &page,
        "async () => {
          await fetch('data:text/plain,own');
          await fetch('/file');
          const frame = document.createElement('iframe');
          frame.src = '/frame';
          const isThere = new Promise((resolve) => { frame.onload = resolve; });
          document.body.append(frame);
          await isThere;
        }",
    );
    page.hear_out(LONG).expect("all it asked for");
    let asked = asked.lock().unwrap_or_else(PoisonError::into_inner);
    let wanted = ["", "file", "frame"].map(|path| format!("{address}{path}"));
    assert_eq!(*asked, wanted);
}

/// The first command gets its answer only when the second one has been carried out.
pub fn sends_commands_without_waiting_in_between(browser: &Browser) {
    let page = open(browser, "");
    let run =
        |script: &str| json!({ "expression": script, "awaitPromise": true, "returnByValue": true });
    let answers = page.send_together(
        "Runtime.evaluate",
        vec![
            run("new Promise((resolve) => { window.go = resolve; })"),
            run("go('gone'); 'second'"),
        ],
    );
    let answers = answers.expect("both answers");
    let words: Vec<&Value> = answers
        .iter()
        .map(|answer| &answer["result"]["value"])
        .collect();
    assert_eq!(words, ["gone", "second"]);
    page.send_together("No.suchCommand", vec![json!({})])
        .expect_err("a command that the browser does not know");
}

pub fn loads_pages_with_the_scripts_that_come_first(browser: &Browser) {
    let page = open(browser, "");
    page.add_init_script("window.order = ['first'];")
        .expect("a script");
    page.add_init_script("window.order.push('second');")
        .expect("a script");
    page.goto(
        "data:text/html,<title>there</title><script>window.order.push('own')</script>",
        LONG,
    )
    .expect("the page");
    let told = "() => [document.title, ...window.order]";
    let wanted = json!(["there", "first", "second", "own"]);
    assert_eq!(read(&page, told), wanted);
    read(&page, "() => { document.title = 'changed'; }");
    page.reload(LONG).expect("the page again");
    assert_eq!(read(&page, told), wanted);
    page.goto("http://127.0.0.1:1/", LONG)
        .expect_err("nobody listens there");
}

pub fn waits_for_a_function_of_the_page(browser: &Browser) {
    let address = empty_page();
    let page = open(browser, "");
    read(
        &page,
        "() => { setTimeout(() => { window.there = 7; }, 700); }",
    );
    page.wait_for_function("(wanted) => window.there === wanted", &json!(7), LONG)
        .expect("it is there after a while");
    let over = page.wait_for_function("() => false", &Value::Null, SHORT);
    let Err(Error::Timeout { limit, reason }) = over else {
        panic!("{over:?} is no time that is over");
    };
    assert_eq!(limit, SHORT.as_millis());
    assert_eq!(reason, "the function said nothing true");
    let broken = page.wait_for_function("() => { throw new Error('no'); }", &Value::Null, LONG);
    assert!(matches!(broken, Err(Error::Engine(_))), "{broken:?}");
    // The page that was asked goes, and the next one is asked in its place.
    page.goto(&address, LONG).expect("the page");
    read(&page, "() => { setTimeout(() => location.reload(), 200); }");
    let again = "() => performance.getEntriesByType('navigation')[0].type === 'reload'";
    page.wait_for_function(again, &Value::Null, LONG)
        .expect("the page after it");
}

pub fn a_page_without_a_clock_cannot_be_paused(browser: &Browser) {
    let page = open(browser, "");
    let refused = page.clock().pause_at(1).expect_err("it has none");
    assert_eq!(
        refused.to_string(),
        "the page has no clock of its own, so install one first"
    );
    // A function that is waited for is asked with each frame of the browser, also when the page draws none.
    page.clock().install(0, 0).expect("a clock");
    page.clock().pause_at(100_000).expect("it stands still");
    page.wait_for_function(
        "() => { window.looks = (window.looks ?? 0) + 1; return window.looks > 3; }",
        &Value::Null,
        LONG,
    )
    .expect("some looks");
}

/// A test can keep a request for ever. Its page must not stay because of it, and neither because of the thread that asks the handlers.
/// The browser itself keeps the tab, as with Playwright.
pub fn a_page_that_answers_for_a_server_goes_when_nobody_has_it(browser: &Browser) {
    let address = empty_page();
    let context = browser
        .new_context(ContextOptions::default())
        .expect("a context");
    let page = context.new_page().expect("a page");
    page.goto(&address, LONG).expect("the page");
    let (sender, held) = std::sync::mpsc::channel();
    let kept: Arc<Mutex<Vec<Route>>> = Arc::default();
    let keeps = Arc::clone(&kept);
    page.route(
        |request| request.url.ends_with("/asked") && request.kind == "xhr",
        move |route| {
            keeps
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(route);
            sender.send(()).expect("the test listens");
        },
    )
    .expect("a route");
    drop(kept);
    read(&page, "() => { fetch('/asked'); }");
    held.recv_timeout(LONG).expect("it is held back");
    // What listens to a page goes when the page does, at the next event of the browser.
    let (listens, heard) = std::sync::mpsc::channel::<()>();
    page.on_event(&["Page.loadEventFired"], move |_, _| {
        // It goes only with the page.
        let _ = listens.send(());
    });
    let next = context.new_page().expect("a page");
    drop(page);
    // The handler goes with the page, and its sender with it.
    let gone = held.recv_timeout(LONG);
    assert_eq!(gone, Err(std::sync::mpsc::RecvTimeoutError::Disconnected));
    next.goto(&address, LONG).expect("the next event");
    let gone = heard.recv_timeout(LONG);
    assert_eq!(gone, Err(std::sync::mpsc::RecvTimeoutError::Disconnected));
}

/// A handler that panics is a fault of the test, and a page that is gone has no requests. Neither holds up what comes after it.
pub fn a_route_that_fails_does_not_stop_the_next(browser: &Browser) {
    let page = open(browser, "");
    page.goto(&empty_page(), LONG).expect("the page");
    page.route(
        |request| request.url.ends_with("/broken"),
        |_| panic!("this handler fails on purpose"),
    )
    .expect("a route");
    page.route(
        |request| request.url.ends_with("/asked"),
        |route| {
            route
                .fulfill(200, "text/plain", b"ours")
                .expect("an answer");
        },
    )
    .expect("a route");
    let ask = "async () => { fetch('/broken'); return (await fetch('/asked')).text(); }";
    assert_eq!(read(&page, ask), "ours");

    let page = open(browser, "");
    page.close().expect("a page that closes");
    for _ in 0..2 {
        page.route(|_| true, drop).expect_err("the page is gone");
    }
}

/// A command that is on its way when its page closes gets no answer from the browser. It fails all the same, and at once.
pub fn a_command_fails_at_once_when_its_page_closes_under_it(browser: &Browser) {
    for in_a_row in [false, false, false, true, true, true] {
        let page = open(browser, "");
        let other = page.clone();
        let sender = std::thread::spawn(move || {
            loop {
                let kept = json!({ "cacheDisabled": true });
                let asked = Instant::now();
                let answer = if in_a_row {
                    let both = vec![kept.clone(), kept];
                    other
                        .send_together("Network.setCacheDisabled", both)
                        .map(drop)
                } else {
                    other.send("Network.setCacheDisabled", kept).map(drop)
                };
                if answer.is_err() {
                    return asked.elapsed();
                }
            }
        });
        page.close().expect("a page that closes");
        let took = sender.join().expect("the sender");
        // Unanswered, it waits for the 30 seconds that a command has.
        assert!(took < LONG, "it waited {took:?}");
    }
}

pub fn has_the_size_the_medium_and_the_words_it_was_given(browser: &Browser) {
    let options = ContextOptions {
        viewport: (800, 600),
        device_scale_factor: 2.0,
        locale: Some("de-DE".to_owned()),
        timezone: Some("Pacific/Auckland".to_owned()),
        permissions: vec![
            "clipboard-read".to_owned(),
            "clipboard-write".to_owned(),
            "geolocation".to_owned(),
        ],
    };
    let page = browser
        .new_context(options)
        .and_then(|context| context.new_page())
        .expect("a page");
    page.goto("data:text/html,<p>text</p>", LONG)
        .expect("the page");
    let told = "() => [innerWidth, innerHeight, devicePixelRatio, navigator.language, (0.5).toLocaleString(), matchMedia('(prefers-color-scheme: dark)').matches, matchMedia('print').matches]";
    assert_eq!(
        read(&page, told),
        json!([800, 600, 2, "de-DE", "0,5", false, false])
    );
    // It is summer there, thirteen hours before Greenwich.
    let zone = "() => [Intl.DateTimeFormat().resolvedOptions().timeZone, new Date(Date.UTC(2026, 0, 1)).getHours()]";
    assert_eq!(read(&page, zone), json!(["Pacific/Auckland", 13]));
    page.set_viewport_size(500, 400).expect("another size");
    let how = Media {
        media: "print".to_owned(),
        color_scheme: "dark".to_owned(),
        ..Media::default()
    };
    page.emulate_media(&how).expect("another medium");
    assert_eq!(
        read(&page, told),
        json!([500, 400, 2, "de-DE", "0,5", true, true])
    );
    let picture = page.screenshot(LONG).expect("a picture");
    assert_eq!(picture.get(1..4), Some(&b"PNG"[..]));
    // A picture has its size after its first 16 bytes.
    assert_eq!(
        picture.get(16..24),
        Some(&[0, 0, 3, 232, 0, 0, 3, 32][..]),
        "500 by 400, twice as fine"
    );
}

pub fn a_page_may_do_what_its_context_was_given(browser: &Browser) {
    let address = empty_page();
    let state_of = |permissions: Vec<String>, name: &str| {
        let options = ContextOptions {
            permissions,
            ..ContextOptions::default()
        };
        let page = browser
            .new_context(options)
            .and_then(|context| context.new_page())
            .expect("a page");
        // Only a page that came from a server is asked at all.
        let ask = "async (name) => (await navigator.permissions.query({ name })).state";
        page.goto(&address, LONG)
            .and_then(|()| page.evaluate(ask, &json!(name), LONG))
            .expect("the state of a permission")
    };
    for name in ["microphone", "camera", "geolocation"] {
        assert_eq!(state_of(vec![name.to_owned()], name), "granted", "{name}");
        assert_ne!(state_of(Vec::new(), name), "granted", "{name}");
    }
}

const HEARS_THE_MOUSE: &str = "<style>body { margin: 0; height: 3000px; } div { width: 100px; height: 100px; position: absolute; }</style>
  <div id='one' style='left: 0; top: 0'></div><div id='two' style='left: 200px; top: 0'></div>
  <script>
    window.heard = [];
    for (const kind of ['mousedown', 'mousemove', 'mouseup', 'click', 'contextmenu', 'auxclick', 'wheel'])
      addEventListener(kind, (event) => heard.push([kind, event.target.id, event.clientX, event.clientY, event.button, event.buttons].join(' ')));
  </script>";

pub fn the_mouse_goes_where_it_is_told(browser: &Browser) {
    let page = open(browser, HEARS_THE_MOUSE);
    page.mouse_move(10.0, 10.0, 1).expect("the mouse");
    page.mouse_down(Button::Left).expect("the mouse");
    page.mouse_move(30.0, 50.0, 2).expect("the mouse");
    page.mouse_up(Button::Left).expect("the mouse");
    assert_eq!(
        read(&page, "() => heard.splice(0)"),
        json!([
            "mousemove one 10 10 0 0",
            "mousedown one 10 10 0 1",
            "mousemove one 20 30 0 1",
            "mousemove one 30 50 0 1",
            "mouseup one 30 50 0 0",
            "click one 30 50 0 0",
        ])
    );
    page.mouse_click(250.0, 50.0).expect("the mouse");
    let last = read(&page, "() => heard.splice(0).at(-1)");
    assert_eq!(last, "click two 250 50 0 0");
    // The other two buttons last, because a page that can scroll does so by itself after the middle one.
    for (button, held, sum) in [(Button::Right, 2, 2), (Button::Middle, 1, 4)] {
        page.mouse_down(button).expect("the mouse");
        page.mouse_up(button).expect("the mouse");
        assert_eq!(
            read(
                &page,
                "() => heard.splice(0).filter((one) => one.startsWith('mouse'))"
            ),
            json!([
                format!("mousedown two 250 50 {held} {sum}"),
                format!("mouseup two 250 50 {held} 0"),
            ])
        );
    }
    let page = open(browser, HEARS_THE_MOUSE);
    page.mouse_wheel(0.0, 120.0).expect("the wheel");
    page.wait_for_function("() => scrollY === 120", &Value::Null, LONG)
        .expect("the page goes down");
}

pub fn takes_one_element_to_another(browser: &Browser) {
    let page = open(browser, HEARS_THE_MOUSE);
    page.drag_and_drop("css=#one", "css=#two", LONG)
        .expect("a drag");
    assert_eq!(
        read(&page, "() => heard"),
        json!([
            "mousemove one 50 50 0 0",
            "mousedown one 50 50 0 1",
            "mousemove two 250 50 0 1",
            "mouseup two 250 50 0 0",
            // The browser gives it to what both of them lie in.
            "click  250 50 0 0",
        ])
    );
}

pub fn reads_elements_as_they_are(browser: &Browser) {
    let page = open(
            browser,
            "<style>body { margin: 0; } #box { position: absolute; left: 10px; top: 20px; width: 30px; height: 40px; }</style>
             <div id='box' data-a='b'>a <b>word</b></div><p hidden>gone</p><p>one</p><p>two</p>
             <input value='text'><input type='checkbox' checked><button disabled>off</button><svg></svg>",
        );
    let area = page.bounding_box("css=#box", LONG).expect("a box");
    let wanted = Area {
        x: 10.0,
        y: 20.0,
        width: 30.0,
        height: 40.0,
    };
    assert_eq!(area, Some(wanted));
    assert_eq!((wanted.right(), wanted.bottom()), (40.0, 60.0));
    assert_eq!(wanted.middle(), (25.0, 40.0));
    assert_eq!(
        page.bounding_box("css=[hidden]", LONG).expect("no box"),
        None
    );
    // A frame that is drawn at half its width and three quarters of its height, and so is what lies in it.
    let small = open(
        browser,
        "<iframe style='border:0; width:200px; height:100px; transform:scale(.5,.75)'
             srcdoc='<div id=inner style=width:100px;height:40px></div>'></iframe>",
    );
    let inside = "css=iframe >> internal:control=enter-frame >> css=#inner";
    let area = small.bounding_box(inside, LONG).expect("an answer");
    let area = area.expect("a box in the frame");
    assert_eq!((area.width.round(), area.height.round()), (50.0, 30.0));

    assert!(page.is_visible("css=#box").expect("an answer"));
    assert!(!page.is_visible("css=[hidden]").expect("an answer"));
    assert!(!page.is_visible("css=.nothing").expect("an answer"));
    let many = page.is_visible("css=p").expect_err("there are three");
    assert_eq!(many.to_string(), "strict mode violation: 3 elements");
    assert_eq!(page.count("css=p").expect("a number"), 3);
    assert!(!page.is_enabled("css=button", LONG).expect("an answer"));
    assert!(page.is_enabled("css=#box", LONG).expect("an answer"));

    assert_eq!(page.inner_text("css=#box", LONG).expect("a text"), "a word");
    page.inner_text("css=svg", LONG)
        .expect_err("a drawing has none");
    let gone = page.text_content("css=[hidden]", LONG).expect("a text");
    assert_eq!(gone, "gone");
    let value = page.input_value("css=input >> nth=0", LONG);
    assert_eq!(value.expect("a value"), "text");
    page.input_value("css=#box", LONG)
        .expect_err("a box has no value");
    let attribute = |name| page.get_attribute("css=#box", name, LONG).expect("one");
    assert_eq!(attribute("data-a"), Some("b".to_owned()));
    assert_eq!(attribute("data-b"), None);
    assert!(page.is_checked("css=[type=checkbox]", LONG).expect("a box"));
    page.is_checked("css=#box", LONG)
        .expect_err("no box to check");

    let twice = "(element, more) => Promise.resolve(element.id + more)";
    let answer = page.eval_on_selector("css=#box", twice, &json!("!"), LONG);
    assert_eq!(answer.expect("an answer"), "box!");
    let all = page.eval_on_selector_all("css=.nothing", "(all) => all.length");
    assert_eq!(all.expect("an answer"), 0);
}

pub fn a_step_that_cannot_be_done_says_what_was_missing(browser: &Browser) {
    let page = open(
        browser,
        "<p>one</p><p>two</p><button disabled>off</button><input type='radio' checked>
             <input type='checkbox' onclick='event.preventDefault()'><input id='text'>",
    );
    let ended = |done: Result<(), Error>| done.expect_err("it cannot be done").to_string();
    // What was missing is known after one look, and that took up to 1.8 seconds beside 29 other browsers.
    const ONE_LOOK: Duration = Duration::from_secs(3);
    assert_eq!(
        ended(page.fill("css=.nothing", "a", ONE_LOOK)),
        "Timeout 3000 ms exceeded: waiting for locator('css=.nothing'): there is no such element"
    );
    assert_eq!(
        ended(page.fill("css=p", "a", LONG)),
        "strict mode violation: 2 elements"
    );
    assert_eq!(
        ended(page.fill("css=button", "a", ONE_LOOK)),
        "Timeout 3000 ms exceeded: waiting for locator('css=button'): element is not enabled"
    );
    page.inner_text("css=[", LONG)
        .expect_err("no selector ends like that");
    let call = |selector: &str, function: &str, limit| {
        ended(
            page.eval_on_selector(selector, function, &Value::Null, limit)
                .map(drop),
        )
    };
    assert_eq!(
        call("css=.nothing", "(el) => el.id", SHORT),
        "Timeout 300 ms exceeded: waiting for locator('css=.nothing')"
    );
    // One that throws is not tried again until the time is up.
    let thrown = call("css=#text", "() => { throw new Error('no') }", LONG);
    assert!(thrown.contains("Error: no"), "{thrown}");
    let many = call("css=p", "(el) => el.id", LONG);
    assert!(many.contains("strict mode violation"), "{many}");
    let radio = ended(page.set_checked("css=[type=radio]", false, LONG));
    assert!(radio.starts_with("Cannot uncheck radio button."), "{radio}");
    assert_eq!(
        ended(page.set_checked("css=[type=checkbox]", true, LONG)),
        "Clicking the checkbox did not change its state"
    );
    assert_eq!(ended(page.key_down("Nothing")), "Unknown key: \"Nothing\"");
    assert_eq!(ended(page.key_up("Nothing")), "Unknown key: \"Nothing\"");
    assert_eq!(
        ended(page.wait_for_selector("css=p", "there", true, SHORT)),
        "no state is called there"
    );
    let hidden = ended(page.wait_for_selector("css=#text", "hidden", true, SHORT));
    assert!(
        hidden
            .starts_with("Timeout 300 ms exceeded: waiting for locator('css=#text') to be hidden"),
        "{hidden}"
    );
    for (selector, state) in [
        ("css=#text", "visible"),
        ("css=#text", "attached"),
        ("css=.nothing", "hidden"),
        ("css=.nothing", "detached"),
    ] {
        page.wait_for_selector(selector, state, true, LONG)
            .expect(state);
    }

    // Two frames answer to one name. The first has what is asked for, so taking it would pass.
    let page = open(
        browser,
        "<iframe srcdoc='<p>a</p>'></iframe><iframe srcdoc='<p>b</p>'></iframe>",
    );
    let within = "css=iframe >> internal:control=enter-frame >> css=p";
    let looked = page.expect(within, &Check::Count(1), false, LONG);
    let unmet = looked.expect("a look").expect_err("two frames");
    assert!(unmet.reason.contains("strict mode violation"), "{unmet}");
    let counted = page.count(within).expect_err("two frames").to_string();
    assert!(counted.contains("strict mode violation"), "{counted}");
}

pub fn gives_and_takes_the_focus_and_makes_events(browser: &Browser) {
    let page = open(browser, "<input id='one'><button id='two'>two</button>");
    page.press_sequentially("css=#one", "a\u{e9}", LONG)
        .expect("typing");
    // A key held on Control types nothing, and `ControlOrMeta` is the one of this system.
    page.press("css=#one", "ControlOrMeta+a", LONG)
        .expect("a shortcut");
    page.press("css=#one", "b", LONG).expect("a key");
    let one = page.input_value("css=#one", LONG).expect("a value");
    assert_eq!(one, "b");
    page.blur("css=#one", LONG).expect("no focus");
    assert_eq!(
        read(&page, "() => document.activeElement.localName"),
        "body"
    );
    read(
            &page,
            "() => {
              window.heard = [];
              for (const kind of ['click', 'keydown', 'own'])
                addEventListener(kind, (event) => heard.push(`${event.constructor.name} ${event.type} ${event.key ?? event.button ?? event.detail}`));
            }",
        );
    let two = "css=#two";
    page.dispatch_event(two, "click", &json!({ "button": 2 }), LONG)
        .expect("an event");
    page.dispatch_event(two, "keydown", &json!({ "key": "x" }), LONG)
        .expect("an event");
    page.dispatch_event(two, "own", &Value::Null, LONG)
        .expect("an event");
    assert_eq!(
        read(&page, "() => heard"),
        json!([
            "MouseEvent click 2",
            "KeyboardEvent keydown x",
            "Event own undefined"
        ])
    );
}

pub fn an_assertion_tells_what_it_saw_when_a_property_is_another_one(browser: &Browser) {
    let page = open(browser, "<input tabindex='3'>");
    let values = [
        json!(null),
        json!(true),
        json!(1.5),
        json!(4),
        json!("3"),
        json!([3]),
        json!({ "a": 3 }),
    ];
    for value in values {
        let check = Check::JsProperty("tabIndex".to_owned(), value.clone());
        let unmet = page
            .expect("css=input", &check, false, SHORT)
            .expect("an answer")
            .expect_err("it is 3");
        assert!(unmet.found.to_string().contains('3'), "{value}: {unmet}");
    }
    let check = Check::JsProperty("tabIndex".to_owned(), json!(3));
    page.expect("css=input", &check, false, LONG)
        .expect("an answer")
        .expect("it is 3");
    let own = json!({ "list": [1, 1.5, null, "a"], "is": true });
    let give = "(element, own) => { element.own = own; }";
    page.eval_on_selector("css=input", give, &own, LONG)
        .expect("a property");
    for (name, value) in [
        ("own", own.clone()),
        ("own.list", own["list"].clone()),
        ("own.is", json!(true)),
    ] {
        let check = Check::JsProperty(name.to_owned(), value);
        page.expect("css=input", &check, false, LONG)
            .expect("an answer")
            .expect(name);
    }
}

pub fn a_browser_that_has_ended_answers_no_more(program: PathBuf) {
    let how = Launch {
        program: Some(program),
        switches: vec!["--window-name=ours".to_owned()],
        without: vec!["--hide-scrollbars".to_owned()],
    };
    let browser = Browser::launch(&how).expect("Chromium starts");
    // The other browsers here draw none, and there a page is as wide as its window.
    let page = open(&browser, "<style>html { overflow-y: scroll; }</style>");
    let has_scrollbar = "() => document.documentElement.clientWidth < innerWidth";
    assert_eq!(read(&page, has_scrollbar), true);
    assert!(browser.is_connected());
    assert!(browser.answers(LONG));
    let context = browser
        .new_context(ContextOptions::default())
        .expect("a context");
    let page = context.new_page().expect("a page");
    context.close().expect("the pages go with their context");
    page.send("Runtime.evaluate", json!({ "expression": "1" }))
        .expect_err("the page is gone");
    browser.close().expect("Chromium ends");
    assert!(!browser.answers(SHORT));
    let nowhere = Launch {
        program: Some("no such program".into()),
        ..Launch::default()
    };
    assert!(Browser::launch(&nowhere).is_err());
}
