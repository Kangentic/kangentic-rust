//! A browser that somebody else has started, such as the one inside of a program.
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use kangentic_browser_page::{Browser, Check, Media, Page, Text};
use serde_json::{Value, json};

const LONG: Duration = Duration::from_secs(5);
const SHORT: Duration = Duration::from_millis(300);

fn read(page: &Page, function: &str) -> Value {
    page.evaluate(function, &Value::Null, LONG)
        .expect("an answer")
}

/// A program that is ended also when its test fails.
struct Ended(Child);

impl Drop for Ended {
    fn drop(&mut self) {
        // One that is gone already is what this wants.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A browser that somebody else has started, with a window of its own size, stays as it is.
pub fn keeps_what_it_has(program: PathBuf) {
    let mut command = Command::new(program);
    command
        .args([
            "--remote-debugging-port=0",
            "--no-sandbox",
            "--disable-popup-blocking",
            "--window-size=900,700",
            "data:text/html,<p>here before</p>",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut running = Ended(command.spawn().expect("Chromium starts"));
    let said = BufReader::new(running.0.stderr.take().expect("its words"));
    let mut lines = said.lines().map_while(Result::ok);
    let address = lines
        .find_map(|line| Some(line.strip_prefix("DevTools listening on ")?.to_owned()))
        .expect("the address of its DevTools");
    // It must be able to go on talking.
    std::thread::spawn(move || lines.for_each(drop));

    let browser = Browser::connect(&address, LONG).expect("a browser to take");
    let pages = || browser.pages(LONG).expect("its pages");
    let first = pages().remove(0);
    // Its DevTools listens before the page that it starts with has loaded.
    first
        .expect(
            "css=p",
            &Check::Text(Text::from("here before")),
            false,
            LONG,
        )
        .expect("a look")
        .expect("the text of the page it starts with");
    let look = "() => [document.body.innerText, innerWidth, navigator.webdriver]";
    // The last value is what a browser without a window says by itself. The engine can hide it, and must not.
    assert_eq!(read(&first, look), json!(["here before", 900, true]));
    let dark = Media {
        color_scheme: "dark".to_owned(),
        ..Media::default()
    };
    first.emulate_media(&dark).expect("another medium");
    let is_dark = "() => matchMedia('(prefers-color-scheme: dark)').matches";
    assert_eq!(read(&first, is_dark), true);
    assert_eq!(pages().len(), 1);
    assert_eq!(pages()[0].id(), first.id());

    read(
        &first,
        "() => { window.open('').document.write('<p>later</p>'); }",
    );
    let end = Instant::now() + LONG;
    let second = loop {
        let new = pages().into_iter().find(|page| page.id() != first.id());
        if let Some(page) = new {
            break page;
        }
        assert!(Instant::now() < end, "the new page never came");
        std::thread::sleep(Duration::from_millis(20));
    };
    let words = Check::Text(Text::from("later"));
    second
        .expect("css=p", &words, false, LONG)
        .expect("a look")
        .expect("the text of the new page");

    assert!(browser.has(&second).expect("an answer"));
    // It closes itself, as a window of a program does.
    read(&second, "() => { setTimeout(() => window.close(), 0); }");
    let end = Instant::now() + LONG;
    while browser.has(&second).expect("an answer") {
        assert!(Instant::now() < end, "the closed page is still there");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(browser.has(&first).expect("an answer"));

    browser.close().expect("it lets go");
    let again = Browser::connect(&address, LONG).expect("it still runs");
    let left = again.pages(LONG).expect("its pages");
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].id(), first.id());
    assert!(Browser::connect("ws://127.0.0.1:9/", SHORT).is_err());
}
