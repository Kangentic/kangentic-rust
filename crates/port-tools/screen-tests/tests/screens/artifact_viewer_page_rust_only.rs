//! The page that shows a canvas is a program of its own, in a page of its own. While the Designer works it draws the canvas's dots in the
//! accent color. In the app this page is a window over the app's, so it draws the edge around the canvas too. 0.74.0 has neither. Without
//! these, they stay when nobody works, stand still while the canvas moves under them, move for somebody who wants no motion, or the edge is
//! lost on a light board and is in the picture that goes to the Designer. The last case is Escape, which on 0.74.0 leaves a live board
//! at once, with a drag or a lit tool still there.
//! The other cases of that page are in `tests/app/screens/artifact-viewer-page.spec.ts`. `scripts/port-spec.mjs` builds it for both.
use kangentic_browser_page::Media;
use serde_json::{Value, json};

use crate::canvas_page::{call, events, kind, load_viewer, serve};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::{Open, Page};
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "the accent in the page's address is there from its first paint, and a theme brings another",
        accent_of_the_app,
    ),
    (
        "the canvas's dots take the accent while the Designer works, pan with the canvas, and rest once it stops",
        dots_of_the_canvas,
    ),
    (
        "with less motion the canvas's dots stand still, and they come and go at once",
        dots_without_motion,
    ),
    (
        "the page draws the edge only when the app asks for it, does with it what the dots do, and takes it away at a word",
        edge_when_asked,
    ),
    (
        "the line of the edge is thicker over a light board than over a dark one",
        edge_over_boards,
    ),
    ("a PDF has the edge over it, and no dots", edge_over_a_pdf),
    (
        "Escape undoes one thing: a drag, then the lit tool, which the view turns off, then the live board",
        escape_undoes_one_thing,
    ),
]);

const DOTS: &str = "#designer-dots";
const LINE: &str = ".designer-edge-line";
const LINE_OVER_LIGHT: &str = ".designer-edge-over-light";
const MANIFEST: &str = r#"{"boards":[
  {"file":"board-one.html","title":"Board one","width":400},
  {"file":"board-two.html","title":"Board two","width":400}
]}"#;
const BOARD: &str = "<!doctype html><html><body><p>A board</p></body></html>";

/// The page with `query` behind its token, and no canvas yet.
#[track_caller]
fn open_page(query: &str) -> Page {
    open_page_of(query, BOARD)
}

#[track_caller]
fn open_page_of(query: &str, board: &str) -> Page {
    let page = Page::open(&Open {
        size: Some((600, 400)),
        ..Open::default()
    });
    let board = board.to_owned();
    // It answers as the app's own server does, for a canvas that has two boards.
    serve(&page, move |path| {
        if path.ends_with("/canvas.json") {
            Some(("application/json", MANIFEST.into()))
        } else if path.ends_with(".html") || path.ends_with("/Brief.pdf") {
            // A page stands in for the PDF, because Chromium's own viewer of one is not what is looked at.
            Some(("text/html; charset=utf-8", board.clone().into()))
        } else {
            None
        }
    });
    load_viewer(&page, query);
    page
}

#[track_caller]
fn open_canvas() -> Page {
    open_canvas_of(BOARD)
}

#[track_caller]
fn open_canvas_of(board: &str) -> Page {
    let page = open_page_of("", board);
    let shown = call(&page, "show", &json!([{ "version": 1, "kind": "canvas" }]));
    assert_eq!(shown["ok"], true, "{shown}");
    page
}

/// How opaque the sign is, and what moves in it.
#[track_caller]
fn dots(page: &Page) -> Value {
    look_of(page, DOTS)
}

#[track_caller]
fn look_of(page: &Page, part: &str) -> Value {
    page.locator(part).evaluate(
        "(element) => ({
          opacity: Number(getComputedStyle(element).opacity),
          moving: element.getAnimations({ subtree: true }).map((animation) => animation.constructor.name),
        })",
    )
}

fn looks(opacity: u32, moving: &[&str]) -> Value {
    json!({ "opacity": opacity, "moving": moving })
}

/// Tells whether the Designer works, and whether the app's Animations are off.
#[track_caller]
fn tell(page: &Page, is_working: bool, is_still: bool) {
    call(page, "setDesignerWorking", &json!([is_working, is_still]));
}

#[track_caller]
fn expect_accent(page: &Page, color: &str) {
    let accent = || {
        page.evaluate(
            "() => document.documentElement.style.getPropertyValue('--viewer-working').trim()",
        )
    };
    poll(accent).to_be(color);
}

fn accent_of_the_app() {
    let page = open_page("&accent=rgb(4%2C%205%2C%206)");
    expect_accent(&page, "rgb(4, 5, 6)");
    call(
        &page,
        "setTheme",
        &json!(["dark", { "accent": "rgb(1, 2, 3)" }]),
    );
    expect_accent(&page, "rgb(1, 2, 3)");
    // What is no color changes nothing.
    call(
        &page,
        "setTheme",
        &json!(["dark", { "accent": "no color" }]),
    );
    expect_accent(&page, "rgb(1, 2, 3)");
}

fn dots_of_the_canvas() {
    let page = open_canvas();
    call(&page, "reset", &json!([true]));
    call(
        &page,
        "setTheme",
        &json!(["dark", { "accent": "rgb(1, 2, 3)" }]),
    );
    assert_eq!(dots(&page), looks(0, &[]));

    // The first word after a load tells how things stand. It is no news, so nothing fades in.
    tell(&page, true, false);
    assert_eq!(dots(&page), looks(1, &["CSSAnimation"]));
    let picture = page
        .locator(DOTS)
        .evaluate("(element) => getComputedStyle(element, '::before').backgroundImage");
    // 1 of 255, as the color is mixed with nothing.
    assert!(
        picture
            .as_str()
            .is_some_and(|picture| picture.contains("0.0039")),
        "{picture}"
    );

    // The app's edge is on another page, whose clock began at another moment. Both breathe from whole breaths on the wall clock.
    let off_beat: f64 = page.read(
        "(dots) => {
          const moving = document.querySelector(dots).getAnimations({ subtree: true });
          const breath = moving.find((animation) => animation instanceof CSSAnimation);
          if (typeof breath?.startTime !== 'number') return 5000;
          const past = (performance.timeOrigin + breath.startTime) % 5000;
          return Math.min(past, 5000 - past);
        }",
        DOTS,
    );
    assert!(off_beat < 5.0, "{off_beat} ms beside the beat");

    // A canvas holds its dots still until its boards are seen.
    expect(&page.locator("#layer")).to_have_css("opacity", "1");
    let places = || -> [String; 2] {
        page.read(
            "(dots) => [
              getComputedStyle(document.querySelector('#canvas')).backgroundPosition,
              getComputedStyle(document.querySelector(dots), '::before').backgroundPosition,
            ]",
            DOTS,
        )
    };
    let [before, _] = places();
    call(&page, "zoomBy", &json!([1.3]));
    call(
        &page,
        "setView",
        &json!([{ "x": -37, "y": -53, "zoom": 1.3 }]),
    );
    let [gray, accent] = poll(places).until(|[gray, _]| *gray != before);
    assert_eq!(accent, gray);

    // The breath goes on under the fade, or the dots would jump. Read in the page, because the fade takes half a second.
    let going: Vec<String> = page.read(
        "async (dots) => {
          window.__kngViewer.setDesignerWorking(false, false);
          await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
          const moving = document.querySelector(dots).getAnimations({ subtree: true });
          return moving.map((animation) => animation.constructor.name).sort();
        }",
        DOTS,
    );
    assert_eq!(going, ["CSSAnimation", "CSSTransition"]);
    poll(|| dots(&page)).to_be(looks(0, &[]));

    // A turn that starts again inside the fade keeps its breath. There is nothing to poll for, since the timer of the fade must
    // not fire. A longer one that is set after it fires after it.
    tell(&page, true, false);
    poll(|| dots(&page)).to_be(looks(1, &["CSSAnimation"]));
    page.evaluate(
        "async () => {
          window.__kngViewer.setDesignerWorking(false, false);
          window.__kngViewer.setDesignerWorking(true, false);
          await new Promise((resolve) => setTimeout(resolve, 600));
        }",
    );
    assert_eq!(dots(&page), looks(1, &["CSSAnimation"]));
}

/// Asks for the edge, or takes it away. The answer says which.
#[track_caller]
fn ask_for_edge(page: &Page, is_wanted: bool) {
    assert_eq!(
        call(page, "setDesignerEdge", &json!([is_wanted])),
        is_wanted
    );
}

fn edge_when_asked() {
    let page = open_canvas();
    let is_drawn = || page.locator(LINE).try_bounding_box().is_some();
    let edge = || [LINE, LINE_OVER_LIGHT].map(|line| look_of(&page, line));
    let both = |opacity: u32, moving: &[&str]| [looks(opacity, moving), looks(opacity, moving)];

    // In the web demo the app draws over this page, and asks for nothing.
    tell(&page, true, false);
    assert!(!is_drawn());

    // Asked for in the middle of a turn, it is there at once. From then on both parts of the sign go together.
    ask_for_edge(&page, true);
    assert!(is_drawn());
    assert_eq!(edge(), both(1, &["CSSAnimation"]));
    tell(&page, false, false);
    poll(edge).to_be(both(0, &[]));
    poll(|| dots(&page)).to_be(looks(0, &[]));
    tell(&page, true, false);
    poll(edge).to_be(both(1, &["CSSAnimation"]));
    let starts: Vec<f64> = page.read(
        "() => {
          const inAll = document.getAnimations().filter((animation) => animation.animationName === 'designer-breathe');
          return inAll.map((breath) => breath.startTime);
        }",
        (),
    );
    assert_eq!(starts.len(), 3, "{starts:?}");
    assert!(
        starts.iter().all(|start| (start - starts[0]).abs() < 1.0),
        "{starts:?}"
    );

    // A picture of the canvas has the dots as part of its ground, and no edge.
    ask_for_edge(&page, false);
    assert!(!is_drawn());
    assert_eq!(dots(&page), looks(1, &["CSSAnimation"]));
    // What changes meanwhile is there when it comes back.
    tell(&page, true, true);
    ask_for_edge(&page, true);
    assert_eq!(edge(), both(1, &[]));
}

/// The first points of the row in the middle of the page, from its left edge.
const LEFT_POINTS: &str = "async (picture) => {
  const image = new Image();
  image.src = `data:image/png;base64,${picture}`;
  await image.decode();
  const canvas = new OffscreenCanvas(image.width, image.height);
  const context = canvas.getContext('2d');
  context.drawImage(image, 0, 0);
  const { data } = context.getImageData(0, Math.floor(image.height / 2), 6, 1);
  return [0, 1, 2, 3, 4, 5].map((place) => (data[place * 4] + data[place * 4 + 1] + data[place * 4 + 2]) / 3);
}";

/// How light each of these points is with the edge, from 0 to 255, over a gray board of this lightness that reaches past the page.
#[track_caller]
fn points_over(lightness: u8) -> Vec<f64> {
    let board = format!(
        "<!doctype html><html><body style=\"margin:0;height:600px;background:rgb({lightness},{lightness},{lightness})\"></body></html>"
    );
    let page = open_canvas_of(&board);
    call(&page, "setTheme", &json!(["dark", { "accent": "#3b82f6" }]));
    // Its middle goes to the left edge of the page.
    let place = || {
        page.evaluate(
            "() => {
              const { left, top, width, height } = document.querySelector('.board-frame').getBoundingClientRect();
              return { left, top, width, height };
            }",
        )
    };
    call(&page, "setView", &json!([{ "x": 0, "y": 0, "zoom": 3 }]));
    let at = poll(place).until(|at| at["height"].as_f64() > Some(200.0));
    let number = |name: &str| at[name].as_f64().unwrap_or_default();
    let view = json!([{
        "x": -number("left") - number("width") / 2.0,
        "y": 200.0 - number("top") - number("height") / 2.0,
        "zoom": 3,
    }]);
    call(&page, "setView", &view);
    poll(place).until(|at| at["left"].as_f64() < Some(-50.0) && at["top"].as_f64() < Some(150.0));
    // With less motion it stands at full strength. Without the edge there is nothing but the board, once that has come.
    tell(&page, true, true);
    let points = || -> Vec<f64> { page.read(LEFT_POINTS, page.locator("#canvas").screenshot()) };
    poll(points).to_be(vec![f64::from(lightness); 6]);
    ask_for_edge(&page, true);
    points()
}

fn edge_over_boards() {
    // The line is 2 points wide, and the glow begins behind it. Over a light board a third point belongs to the line.
    let light = points_over(255);
    assert!(light[1] < 110.0 && light[2] < 110.0, "{light:?}");
    assert!(light[3] > light[2] + 60.0, "{light:?}");
    let dark = points_over(12);
    assert!(dark[1] > 60.0, "{dark:?}");
    assert!(dark[2] < dark[1] - 25.0, "{dark:?}");
    assert!((dark[2] - dark[3]).abs() < 8.0, "{dark:?}");
}

fn edge_over_a_pdf() {
    let white = "<!doctype html><html><body style=\"margin:0;background:white\"></body></html>";
    let page = open_page_of("", white);
    call(&page, "setTheme", &json!(["dark", { "accent": "#3b82f6" }]));
    let pdf = json!([{ "version": "original", "kind": "page", "pdf": "Brief.pdf" }]);
    let shown = call(&page, "show", &pdf);
    assert_eq!(shown["ok"], true, "{shown}");
    tell(&page, true, true);
    let points = || -> Vec<f64> { page.read(LEFT_POINTS, page.locator("#document").screenshot()) };
    poll(points).to_be(vec![255.0; 6]);
    ask_for_edge(&page, true);
    let edge = points();
    assert!(edge[1] < 110.0 && edge[2] < 110.0, "{edge:?}");
    assert!(edge[3] > edge[2] + 60.0, "{edge:?}");
    // They belong to the canvas, which is not there.
    assert!(page.locator(DOTS).try_bounding_box().is_none());
}

fn dots_without_motion() {
    let page = open_canvas();
    let wish = |reduced_motion: &str| {
        page.emulate_media(&Media {
            reduced_motion: reduced_motion.to_owned(),
            ..Media::default()
        });
    };
    // The visitor of the web demo says it to the browser.
    wish("reduce");
    tell(&page, true, false);
    expect(&page.locator(DOTS)).to_have_attribute("data-breathes", "");
    assert_eq!(dots(&page), looks(1, &[]));
    tell(&page, false, false);
    assert_eq!(dots(&page), looks(0, &[]));

    // The app says with each word whether its Animations are off.
    wish("no-preference");
    tell(&page, true, true);
    assert_eq!(dots(&page), looks(1, &[]));
    tell(&page, false, true);
    assert_eq!(dots(&page), looks(0, &[]));
}

/// What Escape and the drags have said since the last look. An Enter's own event closes the list, so nothing is still on its way.
#[track_caller]
fn said(page: &Page, seen: &mut Vec<Value>) -> Vec<String> {
    seen.clear();
    page.press("Control+Enter");
    poll(|| {
        seen.extend(events(page));
        seen.iter().any(|event| kind(event) == "send")
    })
    .to_be(true);
    seen.iter()
        .map(|event| kind(event).to_owned())
        .filter(|one| {
            ["escape", "live", "viewKey", "stroke", "box", "pick"].contains(&one.as_str())
        })
        .collect()
}

/// As the first board's own page says it.
#[track_caller]
fn escape_from_the_board(page: &Page) {
    let body = page.frame_locator("section.board iframe >> nth=0");
    body.locator("body")
        .evaluate("() => window.parent.postMessage({ kngGesture: { kind: 'escape' } }, '*')");
}

#[track_caller]
fn expect_live(board: &Locator, is_live: bool) {
    expect(board).to_have_attribute("data-live", if is_live { "true" } else { "false" });
}

fn escape_undoes_one_thing() {
    set_timeout(30_000);
    let page = open_canvas();
    call(&page, "reset", &json!([true]));
    let board = page.locator("section.board").first();
    let canvas = page.locator("#canvas");
    let frame = board.locator(".board-frame").bounding_box();
    let (x, y) = (frame.x + frame.width / 2.0, frame.y + 60.0);
    let mut seen = Vec::new();
    let tool = |name: &str| {
        call(&page, "setTool", &json!([name]));
    };
    let be_live = || {
        call(&page, "setLive", &json!([0]));
    };
    tool("none");
    be_live();
    canvas.focus();
    said(&page, &mut seen);

    for (lit, mark, said_of_it) in [
        ("draw", ".mark-stroke", "stroke"),
        ("select", ".mark-box-drag", "box"),
    ] {
        // With a tool lit, Escape on the canvas or in the live page asks the view and leaves the board live.
        tool(lit);
        page.press("Escape");
        assert_eq!(said(&page, &mut seen), ["escape"], "{lit}");
        seen.retain(|event| kind(event) == "escape");
        assert_eq!(seen, [json!({ "type": "escape" })], "{lit}");
        // The board's own is marked, since its page can forge one.
        escape_from_the_board(&page);
        let mut from_board = Vec::new();
        poll(|| {
            from_board.extend(events(&page));
            from_board.retain(|event| kind(event) == "escape");
            from_board.clone()
        })
        .to_be(vec![json!({ "type": "escape", "fromBoard": true })]);
        expect_live(&board, true);

        // Escape in the middle of a drag drops it, and the next drag marks.
        let drag = || {
            page.mouse_move(x, y);
            page.mouse_down();
            page.mouse_move_in(x + 60.0, y + 40.0, 6);
        };
        drag();
        let drawn = board.locator(mark);
        expect(&drawn).to_have_count(1);
        page.press("Escape");
        expect(&drawn).to_have_count(0);
        // The rest of the same drag draws nothing.
        page.mouse_move_in(x + 90.0, y + 60.0, 4);
        expect(&drawn).to_have_count(0);
        page.mouse_up();
        assert!(said(&page, &mut seen).is_empty(), "{lit}: {seen:?}");
        expect(&canvas).to_have_attribute("data-tool", lit);

        drag();
        page.mouse_up();
        assert_eq!(said(&page, &mut seen), [said_of_it], "{lit}");
        call(&page, "setMarks", &json!([[]]));
    }

    // Held down it is one press, on the canvas and with the tool off in between.
    page.key_down("Escape");
    tool("none");
    page.key_down("Escape");
    page.key_down("Escape");
    page.key_up("Escape");
    assert_eq!(said(&page, &mut seen), ["escape"]);
    expect_live(&board, true);

    // The Timeline takes it before a live board.
    call(&page, "setViewOnly", &json!([true]));
    page.press("Escape");
    call(&page, "setViewOnly", &json!([false]));
    assert_eq!(said(&page, &mut seen), ["viewKey"]);
    expect_live(&board, true);

    // With no tool lit it stills the board, and the next one is the view's.
    page.press("Escape");
    expect_live(&board, false);
    page.press("Escape");
    assert_eq!(said(&page, &mut seen), ["live", "escape"]);

    // Stilled from inside its page, the board hands the keyboard back, so the next Escape is heard.
    be_live();
    page.mouse_click(x, y);
    assert_eq!(
        page.evaluate("() => document.activeElement?.tagName"),
        "IFRAME"
    );
    escape_from_the_board(&page);
    expect_live(&board, false);
    said(&page, &mut seen);
    page.press("Escape");
    assert_eq!(said(&page, &mut seen), ["escape"]);

    // A canvas that takes no marks has no lit tool, so it stills the board at once.
    tool("draw");
    call(&page, "setMarking", &json!([false]));
    be_live();
    canvas.focus();
    page.press("Escape");
    expect_live(&board, false);
}
