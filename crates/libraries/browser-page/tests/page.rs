//! What no question of the recording asks: a page as a whole, its console, its mouse, and how a step ends that cannot be done.
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use kangentic_browser_page::{
    Area, Browser, Button, Check, Click, ContextOptions, Error, Launch, Media, Page, Text,
};
use serde_json::{Value, json};

use crate::browser::{chromium, with_browser};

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

/// An animation moves on only when a frame is drawn. A page that is busy draws few, so two looks between two frames see the same place.
#[test]
fn a_moving_element_never_stands_still_on_a_busy_page() {
    with_browser(|browser| {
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
    });
}

#[test]
fn tells_what_the_page_says_and_what_it_did_not_catch() {
    with_browser(|browser| {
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
        page.goto(
            "data:text/html,<script>throw new TypeError('its own')</script><script>throw 'only words'</script>",
            LONG,
        )
        .expect("the page");
        assert_eq!(
            wait_for(&errors, 3).split_off(1),
            ["TypeError: its own", "only words"]
        );
    });
}

#[test]
fn loads_pages_with_the_scripts_that_come_first() {
    with_browser(|browser| {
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
    });
}

#[test]
fn waits_for_a_function_of_the_page() {
    let address = empty_page();
    with_browser(|browser| {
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
    });
}

#[test]
fn has_the_size_the_medium_and_the_words_it_was_given() {
    with_browser(|browser| {
        let options = ContextOptions {
            viewport: (800, 600),
            device_scale_factor: 2.0,
            locale: Some("de-DE".to_owned()),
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
    });
}

#[test]
fn a_page_may_do_what_its_context_was_given() {
    let address = empty_page();
    with_browser(|browser| {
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
    });
}

const HEARS_THE_MOUSE: &str = "<style>body { margin: 0; height: 3000px; } div { width: 100px; height: 100px; position: absolute; }</style>
  <div id='one' style='left: 0; top: 0'></div><div id='two' style='left: 200px; top: 0'></div>
  <script>
    window.heard = [];
    for (const kind of ['mousedown', 'mousemove', 'mouseup', 'click', 'contextmenu', 'auxclick', 'wheel'])
      addEventListener(kind, (event) => heard.push([kind, event.target.id, event.clientX, event.clientY, event.button, event.buttons].join(' ')));
  </script>";

#[test]
fn the_mouse_goes_where_it_is_told() {
    with_browser(|browser| {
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
    });
}

#[test]
fn takes_one_element_to_another() {
    with_browser(|browser| {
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
    });
}

#[test]
fn reads_elements_as_they_are() {
    with_browser(|browser| {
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
    });
}

#[test]
fn a_step_that_cannot_be_done_says_what_was_missing() {
    with_browser(|browser| {
        let page = open(
            browser,
            "<p>one</p><p>two</p><button disabled>off</button><input type='radio' checked>
             <input type='checkbox' onclick='event.preventDefault()'><input id='text'>",
        );
        let ended = |done: Result<(), Error>| done.expect_err("it cannot be done").to_string();
        assert_eq!(
            ended(page.fill("css=.nothing", "a", SHORT)),
            "Timeout 300 ms exceeded: waiting for locator('css=.nothing'): there is no such element"
        );
        assert_eq!(
            ended(page.fill("css=p", "a", SHORT)),
            "strict mode violation: 2 elements"
        );
        assert_eq!(
            ended(page.fill("css=button", "a", SHORT)),
            "Timeout 300 ms exceeded: waiting for locator('css=button'): element is not enabled"
        );
        page.inner_text("css=[", LONG)
            .expect_err("no selector ends like that");
        let radio = page.set_checked("css=[type=radio]", false, SHORT);
        assert!(ended(radio).starts_with("Cannot uncheck radio button."));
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
            hidden.starts_with(
                "Timeout 300 ms exceeded: waiting for locator('css=#text') to be hidden"
            ),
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
    });
}

#[test]
fn gives_and_takes_the_focus_and_makes_events() {
    with_browser(|browser| {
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
    });
}

#[test]
fn a_text_can_come_from_any_kind_of_words() {
    let words = "a word".to_owned();
    assert_eq!(Text::from(&words), Text::from("a word"));
    assert_eq!(Text::from(words), Text::from("a word"));
}

#[test]
fn an_assertion_tells_what_it_saw_when_a_property_is_another_one() {
    with_browser(|browser| {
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
    });
}

#[test]
fn a_browser_that_has_ended_answers_no_more() {
    let Some(program) = chromium() else {
        return;
    };
    let how = Launch {
        program: Some(program),
        switches: vec!["--window-name=ours".to_owned()],
    };
    let browser = Browser::launch(&how).expect("Chromium starts");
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
