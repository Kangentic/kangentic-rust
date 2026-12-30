//! The Artifacts view: what a visitor marks on a canvas, sends to its agent, and copies as a picture.
use std::time::Duration;

use kangentic_browser_page::{Area, Button};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::cycles::{
    ends_first_cycle, first_cycle, has_not_stopped, is_playing, moving, name, open_loop,
};
use crate::expect::{expect, poll};
use crate::frame::{Demo, USUAL, expect_no_errors};
use crate::locator::{Find, Locator};
use crate::page::Open;
use crate::runner::{File, MadeCase};
use crate::scenes::id;
use crate::steps::{must, set_timeout};

pub const FILE: File = File::made(cases).lasting(Duration::from_secs(30));

const VIEW: &str = "artifacts-canvas";
const TASK: &str = "task-cw-subscriptions-layout";
/// The size that a board of this canvas has, in its own pixels.
const BOARD: (f64, f64) = (1280.0, 824.0);

fn cases() -> Vec<MadeCase> {
    let mut cases = vec![MadeCase::new(
        "the registry carries an Artifacts scene that stores a tool and boots twice in one browser",
        || assert!(storing_a_tool().next().is_some()),
    )];
    for scene in storing_a_tool() {
        cases.push(MadeCase::new(
            format!("view={} boots twice in a row in one browser", name(scene)),
            move || twice(scene),
        ));
    }
    cases.push(MadeCase::new(
        "view=artifacts-timeline draws each version's own still on its Timeline card",
        pictures_of_versions,
    ));
    for (width, height) in [(1280, 800), (1600, 1000), (2000, 1020), (2560, 1440)] {
        cases.push(MadeCase::new(
            format!(
                "view=artifacts-canvas marks the search field and the status chips at {width} by {height}"
            ),
            move || marks_at((width, height)),
        ));
    }
    let more: [(&str, fn()); 6] = [
        (
            "view=artifacts-canvas: a Select click marks the element under the pointer",
            select,
        ),
        (
            "view=artifacts-canvas: Send with the scene's note plays the recorded turn, and v2 lands on its save",
            recorded_send,
        ),
        (
            "view=artifacts-canvas: Send with another note is refused with the reason, and the notes stay",
            other_send,
        ),
        (
            "view=artifacts-canvas: Copy puts main's recorded picture of the board on the clipboard",
            copies_the_board,
        ),
        (
            "view=artifacts-canvas: Copy image on a mark puts main's picture cut to the mark's box on the clipboard",
            copies_a_mark,
        ),
        (
            "view=artifacts-canvas: Copy image says so when the capture recorded no picture of the board",
            no_picture,
        ),
    ];
    cases.extend(more.map(|(name, test)| MadeCase::new(name, test)));
    cases
}

/// The scenes that click Select. The app keeps the chosen tool in the browser.
fn storing_a_tool() -> impl Iterator<Item = &'static Value> {
    moving().filter(|scene| {
        let steps = scene["choreography"].to_string();
        name(scene).starts_with("artifacts-") && steps.contains("artifact-tool-select")
    })
}

/// All frames of a site share what is kept. A frame that began with the tool of the one before it switched it off again, and failed.
fn twice(scene: &'static Value) {
    set_timeout(first_cycle(scene) + 45_000);
    let demo = Demo::open();
    demo.goto_ready(&[("view", name(scene)), ("embed", "1")]);
    let kept = || {
        demo.page
            .evaluate("() => localStorage.getItem('kng-artifact-tool')")
    };
    poll(kept).to_be(json!("select"));
    open_loop(&demo, name(scene));
    is_playing(&demo);
    ends_first_cycle(&demo, scene);
    has_not_stopped(&demo);
    expect_no_errors();
}

/// A missing picture is quiet: the card keeps its icon.
fn pictures_of_versions() {
    let demo = Demo::open();
    demo.goto_ready(&[
        ("view", "artifacts-timeline"),
        ("embed", "1"),
        ("still", "1"),
    ]);
    let cards = demo.page.get_by_test_id("artifact-timeline-card");
    let pictures = || {
        cards.evaluate_all(
            r"(cards) => cards.map((card) => {
              const image = card.querySelector('img');
              const isDrawn = !!image && image.complete && image.naturalWidth > 0;
              const picture = image && (/-v(\d+)-[0-9a-f]{8}\.jpg$/.exec(new URL(image.src).pathname)?.[1] ?? image.src);
              return [card.getAttribute('data-version'), isDrawn, picture];
            })",
        )
    };
    poll(pictures).timeout(15_000).to_be(json!([
        ["1", true, "1"],
        ["2", true, "2"],
        ["3", true, "3"]
    ]));
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Note {
    #[serde(default)]
    selector: String,
    #[serde(default)]
    element_text: String,
    text: String,
}

/// Sends the notes of a still, and gives back what the view sent. A still plays nothing, so the stand-in for the core keeps it.
#[track_caller]
fn send(demo: &Demo, count: usize) -> Vec<Note> {
    demo.page.get_by_test_id("artifact-notes-send").click();
    poll(|| -> Vec<Note> {
        demo.page.read(
            "() => (window.__mockArtifactSends ?? []).flatMap((send) => send.input.notes)",
            Value::Null,
        )
    })
    .until(|notes| notes.len() == count)
}

#[track_caller]
fn open_still(demo: &Demo) {
    demo.goto_ready(&[("view", VIEW), ("embed", "1"), ("still", "1")]);
}

/// The scene drags a box from one point of the board to another. In some sizes of the frame that once hit the head of the table.
fn marks_at(size: (u32, u32)) {
    let demo = Demo::open_with(&Open {
        size: Some(size),
        ..USUAL
    });
    open_still(&demo);
    let notes = send(&demo, 1);
    let selector = "main > div.tools > input, main > div.tools > div.chips";
    assert_eq!(notes[0].selector, selector);
    assert_eq!(
        notes[0].element_text,
        "Search subscriptions; Filter by status"
    );
    expect_no_errors();
}

/// The page with the boards of the canvas.
fn viewer(demo: &Demo) -> Locator {
    demo.page.frame_locator(id("ARTIFACT_VIEWER_FRAME"))
}

fn select() {
    let demo = Demo::open();
    open_still(&demo);
    let board = viewer(&demo).locator("iframe[title=\"A. Table\"]");
    let board = board.bounding_box();
    // The heading of the page. It lies outside of the mark that the scene has made.
    let zoom = board.width / BOARD.0;
    demo.page
        .mouse_click(board.x + 120.0 * zoom, board.y + 100.0 * zoom);
    let field = demo.page.get_by_test_id("artifact-mark-note-input");
    expect(&field).to_be_focused();
    field.fill("Make this a link");
    field.press("Enter");
    let notes = send(&demo, 2);
    let picked = notes.iter().find(|note| note.text == "Make this a link");
    let picked = picked.expect("the new note");
    assert_eq!(picked.element_text, "Subscriptions");
    assert_eq!(picked.selector, "main > h1");
    expect_no_errors();
}

#[track_caller]
fn versions(demo: &Demo) -> Value {
    demo.page.evaluate_with(
        "([task, project]) => window.electronAPI.localArtifacts.list(task, project)
          .then((all) => all[0]?.versions.map((version) => version.number) ?? [])",
        [TASK, id("PROJECT_CONTOSO")],
    )
}

/// The note is the one that was recorded, so the answer of the agent plays, and its new version comes where it saved it.
fn recorded_send() {
    set_timeout(120_000);
    let demo = Demo::open();
    demo.goto_ready(&[("view", VIEW), ("embed", "1")]);
    demo.page.get_by_test_id("artifact-notes-send").click();
    poll(|| versions(&demo))
        .timeout(90_000)
        .to_be(json!([1, 2]));
    // Looked at once: to wait until none is there would pass also after one that told of a refusal.
    assert_eq!(demo.page.get_by_test_id("toast").count(), 0);
    expect_no_errors();
}

fn other_send() {
    let demo = Demo::open();
    demo.goto_ready(&[("view", VIEW), ("embed", "1")]);
    let notes = demo.page.get_by_test_id("artifact-note");
    let before = notes.count();
    let own = "Make the header blue";
    demo.page.get_by_test_id("artifact-notes-input").fill(own);
    demo.page.get_by_test_id("artifact-notes-send").click();
    let toast = demo.page.get_by_test_id("toast");
    expect(&toast.get_by_test_id("toast-body"))
        .to_have_text("The demo has no agent to answer this note.");
    expect(&notes).to_have_count(before + 1);
    expect(&demo.page.get_by_test_id("artifact-notes-list")).to_contain_text(own);
    assert_eq!(versions(&demo), json!([1]));
    expect_no_errors();
}

const WITH_CLIPBOARD: Open = Open {
    permissions: &["clipboard-read", "clipboard-write"],
    ..USUAL
};

/// The size of the picture in the clipboard, once the app says that it is there.
#[track_caller]
fn copied(demo: &Demo) -> (f64, f64) {
    expect(&demo.page.get_by_test_id("toast-title")).to_have_text("Image copied");
    demo.page.read(
        "async () => {
          const [item] = await navigator.clipboard.read();
          const { width, height } = await createImageBitmap(await item.getType('image/png'));
          return [width, height];
        }",
        Value::Null,
    )
}

fn copies_the_board() {
    let demo = Demo::open_with(&WITH_CLIPBOARD);
    open_still(&demo);
    viewer(&demo).locator(".board-copy").first().click();
    assert_eq!(copied(&demo), BOARD);
    expect_no_errors();
}

/// A mark on two elements has an outline around each. The picture has both, and 16 pixels around them.
fn copies_a_mark() {
    let demo = Demo::open_with(&WITH_CLIPBOARD);
    demo.goto_ready(&[("view", VIEW), ("embed", "1")]);
    let outlines = viewer(&demo).locator(".mark-outline");
    expect(&outlines.first()).to_be_attached();
    // An outline lies 3 pixels outside of its element.
    let sides = outlines.evaluate_all(
        "(all) => all.map(({ style }) => {
          const [left, top, width, height] = [style.left, style.top, style.width, style.height].map(parseFloat);
          return [left + 3, top + 3, left + width - 3, top + height - 3];
        })",
    );
    let sides: Vec<[f64; 4]> = serde_json::from_value(sides).expect("the sides of each outline");
    assert!(!sides.is_empty(), "the note has no mark");
    let least = |side: usize| sides.iter().map(|one| one[side]).fold(f64::MAX, f64::min);
    let most = |side: usize| sides.iter().map(|one| one[side]).fold(f64::MIN, f64::max);
    let from = |side: usize| (least(side) - 16.0).floor().max(0.0);
    let width = (most(2) + 16.0).ceil().min(BOARD.0) - from(0);
    let height = (most(3) + 16.0).ceil().min(BOARD.1) - from(1);

    // The page below draws the outline, so no element takes the press for it.
    let Area {
        x,
        y,
        width: wide,
        height: high,
    } = outlines.first().bounding_box();
    let engine = demo.page.engine();
    let mouse = engine
        .mouse_move(x + wide / 2.0, y + high / 2.0, 1)
        .and_then(|()| engine.mouse_down(Button::Right))
        .and_then(|()| engine.mouse_up(Button::Right));
    must("the right button", mouse);
    let copy = demo.page.get_by_test_id("artifact-picture-menu-copy");
    copy.click();
    let picture = copied(&demo);
    assert!(
        picture.0 < BOARD.0 && picture.1 < BOARD.1,
        "the whole board"
    );
    let is_near = (picture.0 - width).abs() <= 2.0 && (picture.1 - height).abs() <= 2.0;
    assert!(is_near, "{picture:?} and not {width} by {height}");
    expect_no_errors();
}

/// The view offers no such board, so this asks the stand-in for the core.
fn no_picture() {
    let demo = Demo::open();
    open_still(&demo);
    let refusals: Vec<Option<String>> = demo.page.read(
        "async ([task, project]) => {
          const { list, copyPicture } = window.electronAPI.localArtifacts;
          const [artifact] = await list(task, project);
          const refusal = (version, board) => copyPicture(task, artifact.id, project, version, board)
            .then(() => null, (error) => error.message);
          return [await refusal(1, 99), await refusal('original', 0)];
        }",
        [TASK, id("PROJECT_CONTOSO")],
    );
    let words = "Copy image is not available in the demo for this board.";
    for refusal in refusals {
        assert!(
            refusal.as_ref().is_some_and(|text| text.contains(words)),
            "{refusal:?}"
        );
    }
    expect_no_errors();
}
