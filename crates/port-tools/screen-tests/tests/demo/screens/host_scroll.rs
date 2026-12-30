//! A frame that is half on screen in a longer page never moves that page.
//!
//! `scrollIntoView` and `focus` scroll every box above an element, and in a frame go on into the page around it. The site's page once
//! moved under its reader for that. The headless shell stops at a fixed box, where the real browser goes on, so these take the whole one.
use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;

use crate::cycles::{RATE, has_step, name, plays_a_cycle};
use crate::expect::expect;
use crate::frame::{Demo, READY, SITE_FRAME, USUAL, expect_no_errors};
use crate::locator::Find;
use crate::page::Open;
use crate::runner::{File, MadeCase};
use crate::scenes::{scene, scenes};
use crate::server::Reply;

pub const FILE: File = File::made(cases).lasting(Duration::from_secs(90));

const WHOLE_BROWSER: Open = Open {
    whole: true,
    ..USUAL
};

fn cases() -> Vec<MadeCase> {
    let mut cases = vec![MadeCase::new(
        "the registry carries the cycles that once scrolled the host page",
        || {
            assert!(with_a_scroll().count() > 0);
            assert!(plays_a_cycle(scene("knowledge-graph")));
        },
    )];
    let graph = std::iter::once((scene("knowledge-graph"), Proof::Focus));
    let all = with_a_scroll().map(|scene| (scene, Proof::Scroll));
    for (scene, proof) in all.chain(graph) {
        cases.push(MadeCase::new(
            format!(
                "a frame hosted half on screen in a taller page > view={} under loop=1 never scrolls the page that embeds it",
                name(scene)
            ),
            move || cycle(scene, proof),
        ));
    }
    cases.push(MadeCase::new(
        "a frame hosted half on screen in a taller page > a boot click on a text field the viewport hides leaves the embedding page where it was",
        click_out_of_sight,
    ));
    cases
}

fn with_a_scroll() -> impl Iterator<Item = &'static Value> {
    scenes().filter(|scene| plays_a_cycle(scene) && has_step(scene, "scroll"))
}

/// What shows that a cycle did its part, so that none passes because nothing happened.
#[derive(Clone, Copy)]
enum Proof {
    Scroll,
    /// The canvas of the graph takes the focus at a press.
    Focus,
}

/// The page above and below of the frame, and how much of the frame is out of sight.
const MARGIN: u32 = 1_500;
const OUT_OF_SIGHT: u32 = 500;
const TOP_HALF: u32 = MARGIN - OUT_OF_SIGHT;
const BOTTOM_HALF: u32 = MARGIN + OUT_OF_SIGHT;

/// Opens the frame in a long page that starts at this place, and waits until it is ready. The page lies on another site than the frame, as
/// it does on the web. It is served, because the frame lacks some functions of the browser in a page that has no address.
#[track_caller]
fn host_half(demo: &Demo, wishes: &[(&str, &str)], place: u32) {
    let address = demo.address(wishes).replace('&', "&amp;");
    let (width, height) = SITE_FRAME;
    // It scrolls before the frame loads, because a frame out of sight draws nothing and never starts. It looks at each drawn frame too, so
    // a move that is taken back at once is seen.
    let page = format!(
        "<!doctype html><html><head><link rel=\"icon\" href=\"data:,\"><style>body {{ margin: 0 }} iframe {{ display: block }} div {{ height: {MARGIN}px }}</style></head><body>\
         <div></div><iframe id=\"demo\" width=\"{width}\" height=\"{height}\" style=\"border:0\" src=\"{address}\"></iframe><div></div>\
         <script>
           window.scrollTo(0, {place});
           const start = window.__start = [scrollX, scrollY];
           window.__moves = [];
           const look = () => {{ if (scrollX !== start[0] || scrollY !== start[1]) window.__moves.push([scrollX, scrollY]); }};
           window.addEventListener('scroll', look);
           (function again() {{ look(); requestAnimationFrame(again); }})();
         </script></body></html>"
    );
    demo.server
        .answer(move |path| (path == "/host-half-on-screen.html").then(|| Reply::page(&page)));
    demo.page
        .goto(&demo.server.on_another_site("/host-half-on-screen.html"));
    expect(&demo.hosted().locator("html"))
        .timeout(READY)
        .to_have_attribute("data-demo-ready", "1");
    let start: (f64, f64) = demo.page.read("() => window.__start", Value::Null);
    assert_eq!(start, (0.0, f64::from(place)), "the page began elsewhere");
}

/// Nothing here may scroll the page itself, so no click or the like comes before this.
#[track_caller]
fn has_not_moved(demo: &Demo) {
    let moves: Vec<(f64, f64)> = demo.page.read("() => window.__moves", Value::Null);
    assert!(
        moves.is_empty(),
        "the page moved: {:?}",
        &moves[..moves.len().min(5)]
    );
}

/// Counts what scrolls in the frame. A terminal scrolls as its text comes, whatever the cycle does.
const NOTES_THE_CYCLE: &str = "const did = window.__did = { scrolls: 0, isCanvasFocused: false };
document.addEventListener('scroll', ({ target }) => { if (target instanceof Element && !target.closest('.xterm')) did.scrolls += 1; }, true);
document.addEventListener('focusin', ({ target }) => {
  if (target instanceof Element && target.matches('[data-testid=\"knowledge-graph-canvas\"] canvas')) did.isCanvasFocused = true;
});";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Did {
    scrolls: u32,
    is_canvas_focused: bool,
}

fn cycle(scene: &'static Value, proof: Proof) {
    let demo = Demo::open_with(&WHOLE_BROWSER);
    demo.server.begin_page_with(&format!(
        "window.__demoChoreographyRate = {RATE}; {NOTES_THE_CYCLE}"
    ));
    let wishes = [("view", name(scene)), ("embed", "1"), ("loop", "1")];
    host_half(&demo, &wishes, TOP_HALF);
    let root = demo.hosted().locator("html");
    expect(&root)
        .timeout(60_000)
        .to_have_attribute("data-demo-cycles", "1");
    expect(&root)
        .not()
        .to_have_attribute("data-demo-choreography", "stopped");
    has_not_moved(&demo);
    let did: Did =
        serde_json::from_value(root.evaluate("() => window.__did")).expect("what the cycle did");
    let has_done_it = match proof {
        Proof::Scroll => did.scrolls > 0,
        Proof::Focus => did.is_canvas_focused,
    };
    assert!(has_done_it, "{did:?}");
    expect_no_errors();
}

/// The field of the settings that the scene clicks as it opens.
const FIELD: &str = "[data-testid=\"settings-search\"]";

/// The cycles above begin with the field in sight, where a scroll has nowhere to go. Here it lies above. A still does nothing after it is
/// ready, so whatever moves the page is that click.
fn click_out_of_sight() {
    let scene = scene("dictation-field");
    let first_steps = scene["steps"].as_array().expect("its steps");
    assert!(first_steps.iter().any(|step| step["click"] == FIELD));
    let demo = Demo::open_with(&WHOLE_BROWSER);
    demo.server.begin_page_with(&format!(
        "window.__focused = 0; document.addEventListener('focusin', ({{ target }}) => {{ if (target instanceof Element && target.matches('{FIELD}')) window.__focused += 1; }});"
    ));
    let wishes = [("view", name(scene)), ("embed", "1"), ("still", "1")];
    host_half(&demo, &wishes, BOTTOM_HALF);
    has_not_moved(&demo);
    let field = demo.hosted().locator(FIELD);
    let (bottom, is_focused, count): (f64, bool, u32) = serde_json::from_value(field.evaluate(
        "(field) => [field.getBoundingClientRect().bottom, document.activeElement === field, window.__focused]",
    ))
    .expect("where the field is");
    let bottom = f64::from(MARGIN) + bottom;
    assert!(bottom < f64::from(BOTTOM_HALF), "the field is in sight");
    assert!(is_focused, "the click left the focus elsewhere");
    assert!(count > 0, "the field never took the focus");
    expect_no_errors();
}
