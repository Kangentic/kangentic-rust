//! Opens the demo in a frame like those of the website, so that a scene which fails only there fails here first.
//!
//! The page lies on another site than the frame. The frame has the attributes that the site gives it, and is nearly invisible until it says
//! that it is ready. The site has two shapes of it: a figure in the text, and a dialog at the size of a large screen.
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::Value;

use crate::cycles::{moving, name};
use crate::expect::{expect, poll};
use crate::frame::{Demo, READY, SITE_FRAME, USUAL};
use crate::locator::Find;
use crate::page::Open;
use crate::runner::{File, MadeCase};
use crate::server::Reply;

pub const FILE: File = File::made(cases).lasting(Duration::from_secs(45));

/// Without this a script in such a frame cannot put the focus into a field.
const ALLOW: &str = " allow=\"focus-without-user-activation\"";
/// How long each file of a board is held, as if the page were busy with other frames.
const HOLD: Duration = Duration::from_millis(1_500);

#[derive(Clone, Copy)]
struct Shape {
    name: &'static str,
    /// That of the window too: a frame of another site that is out of sight draws nothing, and never starts.
    size: (u32, u32),
    /// A figure takes no focus and no pointer from the page around it, and plays its scene again and again.
    is_figure: bool,
}

const FIGURE: Shape = Shape {
    name: "an inline figure at 1600x1000",
    size: SITE_FRAME,
    is_figure: true,
};
const DIALOG: Shape = Shape {
    name: "a full size dialog at 2560x1251",
    size: (2560, 1251),
    is_figure: false,
};

fn cases() -> Vec<MadeCase> {
    let mut cases = vec![MadeCase::new(
        "the registry carries choreographed scenes, among them artifacts-canvas",
        || assert!(moving().any(|scene| name(scene) == "artifacts-canvas")),
    )];
    for shape in [FIGURE, DIALOG] {
        for scene in moving() {
            cases.push(MadeCase::new(
                format!(
                    "{} > view={} posts kangentic-demo-ready",
                    shape.name,
                    name(scene)
                ),
                move || is_ready(&open(name(scene), shape, ALLOW)),
            ));
        }
        cases.push(MadeCase::new(
            format!("{} > view=artifacts-canvas posts kangentic-demo-ready with its board files held 1.5s", shape.name),
            move || slow_boards(shape),
        ));
    }
    cases.push(MadeCase::new(
        "a full size dialog without the focus allow > view=artifacts-canvas posts kangentic-demo-error because its note field cannot take focus",
        without_focus,
    ));
    cases
}

#[track_caller]
fn window(shape: Shape) -> Demo {
    Demo::open_with(&Open {
        size: Some(shape.size),
        ..USUAL
    })
}

#[track_caller]
fn open(scene: &str, shape: Shape, allow: &str) -> Demo {
    let demo = window(shape);
    show(&demo, scene, shape, allow);
    demo
}

/// The site keeps the frame at one percent until it is ready. At nothing at all the browser would not draw a board in it, and it would wait
/// for ever.
#[track_caller]
fn show(demo: &Demo, scene: &str, shape: Shape, allow: &str) {
    let (width, height) = shape.size;
    let (inert, again) = if shape.is_figure {
        (" inert", "&amp;loop=1")
    } else {
        ("", "")
    };
    let page = format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><link rel=\"icon\" href=\"data:,\"><style>body {{ margin: 0 }}</style></head><body>\
         <script>window.__demoMessages = []; window.addEventListener('message', ({{ data }}) => {{
           window.__demoMessages.push(data);
           if (data && data.type === 'kangentic-demo-ready') document.getElementById('demo').style.opacity = '1';
         }});</script>\
         <iframe id=\"demo\" title=\"Kangentic web demo\" width=\"{width}\" height=\"{height}\"{inert} sandbox=\"allow-scripts allow-same-origin allow-forms\"\
          referrerpolicy=\"no-referrer\" credentialless{allow} style=\"display:block;border:0;opacity:0.01\"\
          src=\"{}?view={scene}&amp;theme=rust&amp;embed=1{again}\"></iframe></body></html>",
        demo.server.address()
    );
    demo.server
        .answer(move |path| (path == "/site-host.html").then(|| Reply::page(&page)));
    demo.page
        .goto(&demo.server.on_another_site("/site-host.html"));
}

/// The kind of the first message that says how it ended, and the words on the error card.
#[track_caller]
fn outcome(demo: &Demo) -> (String, String) {
    let kind = poll(|| -> Option<String> {
        demo.page.read(
            "() => window.__demoMessages.map((message) => message?.type).find((type) => ['kangentic-demo-ready', 'kangentic-demo-error'].includes(type)) ?? null",
            Value::Null,
        )
    })
    .timeout(READY)
    .until(Option::is_some)
    .expect("a message");
    let card = demo.hosted().get_by_test_id("demo-error");
    let words = card.evaluate_all("(cards) => cards.map((card) => card.innerText.trim()).join()");
    (kind, words.as_str().unwrap_or_default().to_owned())
}

/// A frame plays its steps up to the pose before it is ready, so they have run on the site's terms then.
#[track_caller]
fn is_ready(demo: &Demo) {
    let (kind, words) = outcome(demo);
    assert_eq!(kind, "kangentic-demo-ready", "{words}");
    expect(&demo.page.locator("#demo")).to_have_css("opacity", "1");
}

/// The viewer lays its boards out late then, and a drag that does not wait for it lands on the empty canvas.
fn slow_boards(shape: Shape) {
    let demo = window(shape);
    let has_held = Arc::new(AtomicBool::new(false));
    let holds = Arc::clone(&has_held);
    let boards = format!("{}a/", demo.server.base());
    demo.server.answer(move |path| {
        if path.starts_with(&boards) {
            holds.store(true, Ordering::Relaxed);
            std::thread::sleep(HOLD);
        }
        None
    });
    show(&demo, "artifacts-canvas", shape, ALLOW);
    is_ready(&demo);
    assert!(has_held.load(Ordering::Relaxed), "no board was asked for");
}

/// When this fails, either the browser no longer refuses the focus, and the site can leave the attribute out, or the scene no longer needs
/// a field with the focus.
fn without_focus() {
    let demo = open("artifacts-canvas", DIALOG, "");
    let version: u32 = demo.page.read(
        "() => Number(/Chrome\\/(\\d+)/.exec(navigator.userAgent)[1])",
        Value::Null,
    );
    assert!(version >= 158, "Chromium {version} does not refuse it yet");
    let (kind, words) = outcome(&demo);
    assert_eq!(kind, "kangentic-demo-error");
    let reason = "adds a note only from a focused";
    assert!(words.contains(reason), "{words}");
}
