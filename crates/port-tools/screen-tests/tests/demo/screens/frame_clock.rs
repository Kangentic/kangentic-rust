//! The frame's own clock (`pinClock` in `demo/boot.js`).
//!
//! The site shows a poster until the frame lifts it, so the times on the poster have to be those that the live frame prints, wherever a
//! visitor is. A computer in UTC and `en-US` would pass without that clock. This browser is far from both, and there each assertion
//! below fails without it.
use std::time::Duration;

use serde_json::{Value, json};

use crate::frame::{Demo, USUAL};
use crate::page::Open;
use crate::runner::File;

/// `DEMO_CLOCK_START` in `demo/boot.js`: 9 November 2026, 12:00 UTC.
const START: &str = "Date.UTC(2026, 10, 9, 12, 0, 0)";
/// How far behind the start the page can be when it is read, on a slow computer too.
const MOST_LATE: f64 = 5.0 * 60_000.0;

pub const FILE: File = File::free(&[(
    "the frame keeps its own clock, zone and locale whatever the visitor runs",
    own_clock,
)])
.lasting(Duration::from_secs(30));

fn own_clock() {
    let demo = Demo::open_with(&Open {
        timezone: Some("Pacific/Auckland"),
        locale: Some("de-DE"),
        ..USUAL
    });
    demo.goto_ready(&[("view", "board"), ("embed", "1"), ("still", "1")]);
    let read: Value = demo.page.evaluate(&format!(
        "() => {{
          const now = new Date();
          const noon = new Date({START});
          return {{
            late: [now.getTime() - {START}, Date.now() - {START}],
            month: [now.getUTCFullYear(), now.getUTCMonth()],
            local: [now.getHours(), now.getDate()],
            utc: [now.getUTCHours(), now.getUTCDate()],
            offset: now.getTimezoneOffset(),
            noon: [noon.toLocaleTimeString(), noon.toLocaleDateString()],
            numbers: [(1234.5).toLocaleString(), new Intl.NumberFormat().format(1234.5)],
            zone: new Intl.DateTimeFormat().resolvedOptions().timeZone,
            locale: new Intl.DateTimeFormat().resolvedOptions().locale,
            asked: noon.toLocaleString('de-DE', {{ timeZone: 'Asia/Tokyo' }}),
            askedNumber: (1234.5).toLocaleString('de-DE'),
          }};
        }}"
    ));

    // It opened at the fixed moment, and a still stands a little after it.
    assert_eq!(read["month"], json!([2026, 10]));
    for late in read["late"].as_array().expect("two clocks") {
        let late = late.as_f64().expect("milliseconds");
        assert!(
            (0.0..MOST_LATE).contains(&late),
            "{late} ms after the start"
        );
    }
    // Local time is UTC.
    assert_eq!(read["local"], read["utc"]);
    assert_eq!(read["offset"], 0);
    // What a caller leaves open is UTC and en-US.
    assert_eq!(read["noon"], json!(["12:00:00 PM", "11/9/2026"]));
    assert_eq!(read["numbers"], json!(["1,234.5", "1,234.5"]));
    assert_eq!(read["zone"], "UTC");
    assert_eq!(read["locale"], "en-US");
    // What a caller asks for, it gets: noon is 21:00 in Tokyo, written the German way.
    let asked = read["asked"].as_str().expect("a date");
    assert!(asked.contains("21:00"), "{asked}");
    assert!(asked.contains("9.11.2026"), "{asked}");
    assert_eq!(read["askedNumber"], "1.234,5");
}
