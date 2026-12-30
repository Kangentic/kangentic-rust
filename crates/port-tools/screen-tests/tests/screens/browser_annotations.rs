//! Without these a note or a mark that a user made on a page can get lost, go to the agent twice, or be gone after a Send that failed.
//! The last group runs the scripts that draw the marks in a plain page. Without it a mark can sit in the wrong place, or the page
//! can see a click that was meant for Kangentic.
use serde_json::{Value, json};

use crate::app::{WINDOW, WINDOW_FLOOR, open_app};
use crate::expect::{expect, poll};
use crate::locator::{Button, Find, Locator, Role};
use crate::page::{Open, Page};
use crate::pane_scripts::{
    CLEAR_OUTLINE, HOLD_OUTLINE, RELEASE_OUTLINE, draw_annotations, hover_at_point,
    next_badge_click, pick_at_point,
};
use crate::runner::File;
use crate::steps::must;
use crate::values::assert_matches;

pub const FILE: File = File::free(&[
    (
        "selections and strokes join the active annotation, and Enter in its note starts the next",
        marks_join,
    ),
    (
        "an annotation keeps its page capture when the guest first answers with no pixels",
        empty_captures,
    ),
    (
        "the summary opens the items, and one can go while the rest stay",
        one_item_goes,
    ),
    (
        "removing an annotation closes up the numbers",
        numbers_close_up,
    ),
    (
        "at 20 annotations the New annotation row is gone and the count says why",
        twenty_at_most,
    ),
    (
        "a failed Send keeps every annotation, and one that lands clears back to the single row",
        failed_send,
    ),
    (
        "Ctrl+Enter in a note sends the annotations and starts no row, where plain Enter starts the next and sends nothing",
        send_by_keys,
    ),
    (
        "Ctrl+Enter pressed again while a Send is in flight sends nothing twice",
        sends_once,
    ),
    (
        "an annotation added while a Send is in flight survives the Send",
        added_meanwhile,
    ),
    (
        "a restored draft does not pull focus out of where the user was",
        restored_draft,
    ),
    (
        "a note typed before the first mark becomes annotation 1's note",
        note_before_a_mark,
    ),
    (
        "Ctrl+Z in an empty note takes the last mark, and in a note with text it does not",
        undo,
    ),
    (
        "the list gives way on a short pane, so the page keeps its floor, and shows four rows on a tall one",
        short_pane,
    ),
    (
        "in Mark mode a wheel and a middle-button drag scroll the page, a press that barely moves picks, and one that travels draws",
        gestures,
    ),
    (
        "the page layer, run in a real page > draws into a closed shadow root and reports what is on the page and in view",
        layer_draws,
    ),
    (
        "the page layer, run in a real page > a click on a badge answers the armed call with its number, and the page never sees it",
        badge_click,
    ),
    (
        "the page layer, run in a real page > a Mark click picks the page element at the point, and the page sees no event",
        pick_in_a_page,
    ),
    (
        "the page layer, run in a real page > a pick on a badge or under the hover outline finds the page element beneath, never Kangentic's own",
        pick_beneath,
    ),
]);

const PROJECT_ID: &str = "proj-browser-annotations";
const TASK_ID: &str = "task-browser-annotations";
const PAGE_URL: &str = "http://localhost:5173/";

/// The board with one task that has an agent, and an address for its browser.
#[track_caller]
fn open() -> Page {
    let how = Open {
        size: Some(WINDOW),
        ..Open::default()
    };
    let page = open_app(&how, &[include_str!("seeds/browser_annotations.js")]);
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .wait_visible(15_000);
    // The reset also takes the browser's setting out of the project, so the address comes after it.
    page.evaluate_with(
        "([task, url]) => {
          window.__mockBrowser.reset();
          window.__mockBrowser.seedTaskUrl(task, url);
        }",
        [TASK_ID, PAGE_URL],
    );
    page
}

/// Opens the task's Browser pane, and makes its page answer.
#[track_caller]
fn open_pane(page: &Page) {
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .locator("text=Annotations Browser Task")
        .first()
        .click();
    page.get_by_test_id("task-detail-dialog")
        .wait_visible(5_000);
    let pane = page.get_by_test_id("browser-pane");
    if !pane.is_visible() {
        page.get_by_test_id("browser-toggle").click();
    }
    pane.wait_visible(5_000);
    page.evaluate("() => { window.__playGuest(); }");
}

#[track_caller]
fn open_with_pane() -> Page {
    let page = open();
    open_pane(&page);
    page
}

/// What says how many marks an annotation has. A selection and a stroke have a number each, so two and one read as `21`.
fn items(page: &Page, number: u32) -> Locator {
    page.get_by_test_id(&format!("annotation-items-{number}"))
}

fn note(page: &Page, number: u32) -> Locator {
    page.get_by_test_id(&format!("annotation-note-{number}"))
}

fn row(page: &Page, number: u32) -> Locator {
    page.get_by_test_id(&format!("annotation-row-{number}"))
}

fn composer(page: &Page) -> Locator {
    page.get_by_test_id("annotation-composer")
}

fn send(page: &Page) -> Locator {
    page.get_by_test_id("browser-send")
}

#[track_caller]
fn mark_mode(page: &Page) {
    let toggle = page.get_by_test_id("browser-inspect-toggle");
    if toggle.get_attribute("aria-pressed").as_deref() != Some("true") {
        toggle.click();
    }
    expect(&toggle).to_have_attribute("aria-pressed", "true");
}

#[track_caller]
fn queue_pick(page: &Page, selector: &str, name: &str) {
    page.evaluate_with(
        "(pick) => { window.__queuePick(pick); }",
        json!({ "selector": selector, "name": name }),
    );
}

#[track_caller]
fn pending_picks(page: &Page) -> Value {
    page.evaluate("() => window.__pendingPicks()")
}

/// Clicks the page once for each pick, a selector and a name. A press that does not move is a pick.
#[track_caller]
fn select_elements(page: &Page, picks: &[(&str, &str)]) {
    mark_mode(page);
    let canvas = page.get_by_test_id("browser-overlay").bounding_box();
    let mut x = canvas.x + 120.0;
    for (selector, name) in picks {
        queue_pick(page, selector, name);
        page.mouse_click(x, canvas.y + 80.0);
        // The click asked the page what is under it, and that took this pick.
        poll(|| pending_picks(page)).to_be(0);
        x += 30.0;
    }
}

#[track_caller]
fn draw_stroke(page: &Page, from_x: f64, from_y: f64) {
    mark_mode(page);
    let canvas = page.get_by_test_id("browser-overlay").bounding_box();
    let (x, y) = (canvas.x + from_x, canvas.y + from_y);
    page.mouse_move(x, y);
    page.mouse_down();
    page.mouse_move_in(x + 90.0, y + 40.0, 4);
    page.mouse_up();
}

/// The annotations that are saved and not sent.
#[track_caller]
fn draft_of(page: &Page) -> Value {
    page.evaluate_with(
        "(task) => window.__mockBrowser.getAnnotationDraft(task)",
        TASK_ID,
    )
}

#[track_caller]
fn seed_draft(page: &Page, active: &str, annotations: &[Value]) {
    let draft = json!({ "version": 1, "activeId": active, "annotations": annotations });
    page.evaluate_with(
        "([task, draft]) => { window.__mockBrowser.seedAnnotationDraft(task, draft); }",
        json!([TASK_ID, draft]),
    );
}

/// All that went to the agent.
#[track_caller]
fn sent(page: &Page) -> Vec<Value> {
    page.read("() => window.__mockBrowser.getCaptureCalls()", ())
}

/// The notes in each Send.
#[track_caller]
fn sent_notes(page: &Page) -> Vec<Vec<String>> {
    page.read(
        "() => window.__mockBrowser.getCaptureCalls()
          .map((call) => call.annotations.map((annotation) => annotation.note))",
        (),
    )
}

/// The one annotation of a Send.
#[track_caller]
fn expect_single_annotation(sent: &Value) {
    let annotations = sent["annotations"].as_array().map_or(0, Vec::len);
    assert_eq!(annotations, 1, "it sent {sent}");
    assert_matches(
        &sent["annotations"][0],
        &json!({ "number": 1, "note": "Make this primary" }),
    );
}

/// Each Send from now on waits for its answer.
#[track_caller]
fn hold_sends(page: &Page) {
    page.evaluate("() => { window.__mockBrowser.holdCaptureUntilReleased(); }");
}

#[track_caller]
fn release_sends(page: &Page) {
    page.evaluate("() => { window.__mockBrowser.releaseCapture(); }");
}

fn marks_join() {
    let page = open_with_pane();
    select_elements(&page, &[("#save", "Save"), ("#cancel", "Cancel")]);
    expect(&items(&page, 1)).to_have_text("2");
    draw_stroke(&page, 60.0, 200.0);
    expect(&items(&page, 1)).to_have_text("21");

    expect(&note(&page, 1)).to_be_focused();
    note(&page, 1).fill("Swap these two");
    note(&page, 1).press("Enter");

    expect(&row(&page, 2)).to_have_attribute("data-active", "true");
    expect(&note(&page, 2)).to_be_focused();
    expect(&page.get_by_test_id("annotation-count")).to_have_text("1");

    // It is saved as it changes, so a restart would bring it back.
    poll(|| draft_of(&page)["annotations"][0]["note"].clone()).to_be("Swap these two");
}

/// A page that has drawn nothing yet gives an empty picture. Here the first two are empty and the third is not.
fn empty_captures() {
    let page = open_with_pane();
    page.evaluate(
        r#"() => {
          const webview = document.querySelector('[data-testid="browser-webview"]');
          const realCapture = webview.capturePage;
          let calls = 0;
          window.__captureCalls = () => calls;
          webview.capturePage = () => {
            calls += 1;
            return calls <= 2
              ? Promise.resolve({
                toDataURL: () => 'data:image/png;base64,', getSize: () => ({ width: 0, height: 0 }),
              })
              : realCapture();
          };
        }"#,
    );

    select_elements(&page, &[("#save", "Save")]);
    expect(&items(&page, 1)).to_have_text("1");

    // Until then it names no picture.
    poll(|| draft_of(&page)["annotations"][0]["captureId"].clone())
        .timeout(10_000)
        .until(|capture| !capture.is_null());
    assert_eq!(page.evaluate("() => window.__captureCalls()"), 3);
}

fn one_item_goes() {
    let page = open_with_pane();
    select_elements(&page, &[("#save", "Save"), ("#cancel", "Cancel")]);
    expect(&items(&page, 1)).to_have_text("2");

    items(&page, 1).click();
    let list = page.get_by_test_id("annotation-item-list-1");
    expect(&list).to_be_visible();
    list.get_by_role(&Role::named("button", r#"Remove button "Save""#))
        .click();
    expect(&items(&page, 1)).to_have_text("1");
    expect(&list.get_by_text(r#"button "Cancel""#)).to_be_visible();
}

fn numbers_close_up() {
    let page = open_with_pane();
    select_elements(&page, &[("#a", "A")]);
    note(&page, 1).fill("first");
    note(&page, 1).press("Enter");
    select_elements(&page, &[("#b", "B")]);
    note(&page, 2).fill("second");

    page.get_by_test_id("annotation-remove-1").click();
    expect(&row(&page, 2)).to_have_count(0);
    expect(&note(&page, 1)).to_have_value("second");
}

fn twenty_at_most() {
    let page = open();
    let annotations: Vec<Value> = (0..20)
        .map(|index| {
            json!({
                "id": format!("a{index}"), "note": format!("note {index}"), "url": PAGE_URL,
                "captureId": null,
                "items": [{
                    "id": format!("i{index}"), "kind": "drawing",
                    "strokes": [[{ "x": 10, "y": 10 }, { "x": 80, "y": 40 }]],
                }],
            })
        })
        .collect();
    seed_draft(&page, "a19", &annotations);
    open_pane(&page);

    expect(&row(&page, 20)).to_be_visible();
    expect(&page.get_by_test_id("annotation-new")).to_have_count(0);
    expect(&page.get_by_test_id("annotation-header")).to_have_accessible_description(
        "20 annotations is the most one send carries. Send these, then start again.",
    );
    // Enter starts no other one now.
    note(&page, 20).press("Enter");
    expect(&row(&page, 21)).to_have_count(0);
}

fn failed_send() {
    let page = open_with_pane();
    select_elements(&page, &[("#save", "Save")]);
    note(&page, 1).fill("Make this primary");

    let fail_with = |words: Option<&str>| {
        page.evaluate_with(
            "(words) => { window.__mockBrowser.failCaptureWith(words); }",
            words,
        );
    };
    let not_running = "The agent's terminal is not running.";
    fail_with(Some(not_running));
    send(&page).click();
    expect(&page.get_by_test_id("browser-send-error")).to_have_text(not_running);
    expect(&note(&page, 1)).to_have_value("Make this primary");

    fail_with(None);
    // It is saved before the Send. So when it is gone after it, the Send took it away.
    poll(|| {
        draft_of(&page)["annotations"]
            .as_array()
            .map_or(0, Vec::len)
    })
    .until(|count| *count > 0);
    send(&page).click();
    expect(&composer(&page)).to_have_count(0);
    expect(&page.get_by_test_id("browser-note-input")).to_be_visible();
    expect(&page.get_by_test_id("browser-inspect-toggle"))
        .to_have_attribute("aria-pressed", "false");

    let calls = sent(&page);
    let last = calls.last().expect("a Send arrived");
    assert_eq!(last["projectId"], PROJECT_ID);
    expect_single_annotation(last);
    poll(|| draft_of(&page)).to_be(Value::Null);
}

fn send_by_keys() {
    let page = open_with_pane();
    select_elements(&page, &[("#save", "Save")]);
    note(&page, 1).fill("Make this primary");

    note(&page, 1).press("Enter");
    expect(&row(&page, 2)).to_be_visible();
    assert_eq!(sent(&page).len(), 0, "Enter alone sent something");

    // From the first note the keys send all of them.
    note(&page, 1).focus();
    note(&page, 1).press("Control+Enter");
    poll(|| sent(&page).len()).to_be(1_usize);
    expect_single_annotation(&sent(&page)[0]);
    expect(&composer(&page)).to_have_count(0);
}

fn sends_once() {
    let page = open_with_pane();
    select_elements(&page, &[("#save", "Save")]);
    note(&page, 1).fill("Only once");

    hold_sends(&page);
    note(&page, 1).press("Control+Enter");
    poll(|| sent(&page).len()).to_be(1_usize);
    expect(&send(&page)).to_be_disabled();
    note(&page, 1).press("Control+Enter");
    release_sends(&page);
    expect(&composer(&page)).to_have_count(0);

    // The next one goes the same way, so it arrives after whatever the second press sent.
    select_elements(&page, &[("#next", "Next")]);
    note(&page, 1).fill("The next one");
    note(&page, 1).press("Control+Enter");
    expect(&composer(&page)).to_have_count(0);
    assert_eq!(sent_notes(&page), [["Only once"], ["The next one"]]);
}

fn added_meanwhile() {
    let page = open_with_pane();
    select_elements(&page, &[("#first", "First")]);
    note(&page, 1).fill("Sent one");

    hold_sends(&page);
    send(&page).click();
    // It has arrived and has no answer yet.
    poll(|| sent(&page).len()).to_be(1_usize);
    page.get_by_test_id("annotation-new").click();
    select_elements(&page, &[("#second", "Second")]);
    expect(&items(&page, 2)).to_have_text("1");
    release_sends(&page);

    // The one that was sent is gone. The late one stays with its mark, and is number 1 now.
    expect(&row(&page, 2)).to_have_count(0);
    expect(&note(&page, 1)).to_have_value("");
    expect(&items(&page, 1)).to_have_text("1");
    assert_eq!(sent_notes(&page)[0], ["Sent one"]);
}

fn restored_draft() {
    let page = open();
    let kept = json!({
        "id": "kept", "note": "From before the restart", "url": PAGE_URL, "captureId": null,
        "items": [],
    });
    seed_draft(&page, "kept", &[kept]);
    open_pane(&page);
    expect(&note(&page, 1)).to_have_value("From before the restart");
    // The focus would move in the same step that draws the note, so by now it has or it never will.
    let is_inside =
        page.evaluate(r#"() => !!document.activeElement?.closest('[data-testid="browser-pane"]')"#);
    assert_eq!(is_inside, false, "the pane took the focus");
    expect(&note(&page, 1)).not().to_be_focused();
}

fn note_before_a_mark() {
    let page = open_with_pane();
    let first = page.get_by_test_id("browser-note-input");
    first.fill("The header is too tall");
    draw_stroke(&page, 60.0, 200.0);
    expect(&note(&page, 1)).to_have_value("The header is too tall");
    expect(&first).to_have_count(0);
}

fn undo() {
    let page = open_with_pane();
    select_elements(&page, &[("#a", "A"), ("#b", "B")]);
    expect(&items(&page, 1)).to_have_text("2");

    note(&page, 1).fill("keep");
    note(&page, 1).press("Control+z");
    expect(&items(&page, 1)).to_have_text("2");

    note(&page, 1).fill("");
    note(&page, 1).press("Control+z");
    expect(&items(&page, 1)).to_have_text("1");
}

fn short_pane() {
    let page = open();
    let annotations: Vec<Value> = (0..3)
        .map(|index| {
            json!({
                "id": format!("r{index}"), "note": format!("row {index}"), "url": PAGE_URL,
                "captureId": null, "items": [],
            })
        })
        .collect();
    seed_draft(&page, "r2", &annotations);
    open_pane(&page);
    let rows = page.get_by_test_id("annotation-rows");
    expect(&rows).to_have_attribute("data-compact", "false");

    page.set_viewport_size(WINDOW_FLOOR.0, WINDOW_FLOOR.1);
    expect(&rows).to_have_attribute("data-compact", "true");
    // The list shows one row, so that the active note stays in reach. The page has the rest.
    let content = page.get_by_test_id("browser-webview").bounding_box();
    let list = rows.bounding_box();
    assert!(list.height <= 46.0, "the list is {} high", list.height);
    assert!(
        content.height > 100.0,
        "the page is only {} high",
        content.height
    );
}

/// The kind of each event that the pane sent into the page, and how far it scrolls down.
#[track_caller]
fn wheel_inputs(page: &Page) -> Vec<(String, f64)> {
    page.read(
        "() => window.__wheelInputs.map((input) => [input.type, input.deltaY])",
        (),
    )
}

fn gestures() {
    let page = open_with_pane();
    mark_mode(&page);
    page.evaluate(
        r#"() => {
          window.__wheelInputs = [];
          document.querySelector('[data-testid="browser-webview"]').sendInputEvent = (event) => {
            window.__wheelInputs.push(event);
            return Promise.resolve();
          };
        }"#,
    );
    let canvas = page.get_by_test_id("browser-overlay").bounding_box();
    let (x, y) = canvas.middle();

    // The page gets the wheel the other way round, because Electron counts so.
    page.mouse_move(x, y);
    page.mouse_wheel(0.0, 120.0);
    poll(|| wheel_inputs(&page)).to_be(vec![("mouseWheel".to_owned(), -120.0)]);

    // The middle button takes the page along with the hand, and marks nothing.
    must("the mouse", page.engine().mouse_down(Button::Middle));
    page.mouse_move_in(x, y + 30.0, 3);
    must("the mouse", page.engine().mouse_up(Button::Middle));
    let dragged = || -> f64 {
        let inputs = wheel_inputs(&page);
        inputs.iter().skip(1).map(|(_, delta)| delta).sum()
    };
    poll(dragged).to_be(30.0_f64);
    let inputs = wheel_inputs(&page);
    assert!(
        inputs.iter().all(|(kind, _)| kind == "mouseWheel"),
        "{inputs:?}"
    );
    expect(&row(&page, 1)).to_have_count(0);

    // A press that moves by one pixel is a click.
    queue_pick(&page, "#save", "Save");
    page.mouse_move(x, y);
    page.mouse_down();
    page.mouse_move(x + 1.0, y);
    page.mouse_up();
    poll(|| pending_picks(&page)).to_be(0);
    expect(&items(&page, 1)).to_have_text("1");

    // One that goes on is a stroke.
    draw_stroke(&page, 60.0, 200.0);
    expect(&items(&page, 1)).to_have_text("11");
}

const GUEST_HTML: &str = r#"
<html><body style="margin:0;height:3000px;font:14px sans-serif">
  <div class="field" style="padding:20px"><input placeholder="First"></div>
  <div class="field" style="padding:20px"><input placeholder="Second"></div>
  <button data-testid="save"
    style="position:absolute;left:200px;top:300px;width:120px;height:32px">Save</button>
</body></html>"#;

/// A plain page. The app opens each address as one, and runs its scripts in it.
#[track_caller]
fn open_guest() -> Page {
    let guest = Page::open(&Open {
        size: Some((1000, 700)),
        ..Open::default()
    });
    guest.set_content(GUEST_HTML);
    guest
}

/// Runs a script as the pane does. Its last value is the answer.
#[track_caller]
fn run(guest: &Page, script: &str) -> Value {
    guest.evaluate_with("(source) => (0, eval)(source)", script)
}

/// Draws a mark on the button, a stroke, and one for an element that the page does not have.
#[track_caller]
fn draw_layer(guest: &Page) -> Value {
    let state = json!({
        "hidden": false,
        "barRect": null,
        "hoveredNumber": null,
        "hoveredItemId": null,
        "annotations": [
            { "number": 1, "emphasis": "strong", "items": [{
                "id": "save", "kind": "element", "selector": "button[data-testid=\"save\"]",
                "tag": "button", "name": "Save",
            }] },
            { "number": 2, "emphasis": "faded", "items": [{
                "id": "ink", "kind": "drawing",
                "strokes": [[{ "x": 500, "y": 500 }, { "x": 600, "y": 540 }]],
            }] },
            { "number": 3, "emphasis": "faded", "items": [{
                "id": "gone", "kind": "element", "selector": "#not-here", "tag": "div",
            }] },
        ],
    });
    run(guest, &draw_annotations(&state))
}

/// Counts what arrives at the page's own listeners, where a menu closes on a press outside of it. It comes before the scripts of
/// Kangentic, as the listeners of a page do.
#[track_caller]
fn count_page_events(guest: &Page) {
    guest.evaluate(
        "() => {
          const counts = {};
          window.__pageEvents = counts;
          for (const type of ['keydown', 'pointerdown', 'mousedown', 'click', 'focusin']) {
            counts[type] = 0;
            document.addEventListener(type, () => { counts[type] += 1; });
          }
        }",
    );
}

#[track_caller]
fn assert_nothing_reached_the_page(guest: &Page) {
    assert_eq!(
        guest.evaluate("() => ({ ...window.__pageEvents })"),
        json!({ "keydown": 0, "pointerdown": 0, "mousedown": 0, "click": 0, "focusin": 0 })
    );
}

/// The test id of the element that a click there picks.
#[track_caller]
fn pick_at(guest: &Page, x: f64, y: f64) -> Value {
    run(guest, &pick_at_point(x, y))["testId"].clone()
}

#[track_caller]
fn divs(guest: &Page) -> u64 {
    guest.read("() => document.querySelectorAll('div').length", ())
}

fn layer_draws() {
    let guest = open_guest();
    let before = divs(&guest);

    let status = draw_layer(&guest);
    let seen = json!({ "onPage": true, "inViewport": true });
    assert_eq!(status["items"]["save"], seen);
    assert_eq!(status["items"]["ink"], seen);
    assert_eq!(
        status["items"]["gone"],
        json!({ "onPage": false, "inViewport": false })
    );

    // One element, and nobody can look into it, neither the page nor an agent.
    let host = guest.evaluate(
        "() => {
          const hosts = document.querySelectorAll('[data-kangentic-annotations]');
          return { count: hosts.length, shadowVisible: hosts[0]?.shadowRoot !== null };
        }",
    );
    assert_eq!(host, json!({ "count": 1, "shadowVisible": false }));
    assert_eq!(divs(&guest), before + 1);

    // The marks belong to the page, so the button's leaves the view with it.
    guest.evaluate("() => { window.scrollTo(0, 1200); }");
    let scrolled = draw_layer(&guest);
    assert_eq!(scrolled["scrollY"], 1200.0);
    assert_eq!(scrolled["items"]["save"]["inViewport"], false);
    assert_eq!(scrolled["items"]["save"]["onPage"], true);
}

fn badge_click() {
    let guest = open_guest();
    count_page_events(&guest);
    guest.evaluate(
        "() => {
          window.__pageClicks = 0;
          document.querySelector('button')
            .addEventListener('click', () => { window.__pageClicks += 1; });
        }",
    );
    draw_layer(&guest);

    // The page keeps the answer. The call waits before the click comes, or it could miss it.
    guest.evaluate_with(
        "(source) => {
          window.__badgeAnswer = 'pending';
          (0, eval)(source).then((answer) => { window.__badgeAnswer = answer; });
        }",
        next_badge_click(),
    );
    // The badge of the first one has its middle on the button's left upper corner.
    guest.mouse_click(202.0, 302.0);
    poll(|| guest.evaluate("() => window.__badgeAnswer")).to_be(json!({ "activate": 1 }));
    assert_eq!(guest.evaluate("() => window.__pageClicks"), 0);
    // The press before the click is not for the page either.
    assert_nothing_reached_the_page(&guest);
}

fn pick_in_a_page() {
    let guest = open_guest();
    count_page_events(&guest);
    assert_eq!(pick_at(&guest, 260.0, 316.0), "save");
    // The pane took the press, so the script only reads.
    assert_nothing_reached_the_page(&guest);
}

fn pick_beneath() {
    let guest = open_guest();
    draw_layer(&guest);
    // On the badge.
    assert_eq!(pick_at(&guest, 202.0, 302.0), "save");

    // The outline lies over the button that it is about.
    let hover = || {
        run(&guest, &hover_at_point(260.0, 316.0));
    };
    hover();
    let outline = guest.evaluate(
        "() => {
          const outline = document.querySelector('[data-kangentic-inspector]');
          if (!outline) return null;
          const { left, top, width } = outline.style;
          return { left, top, width };
        }",
    );
    assert_eq!(
        outline,
        json!({ "left": "200px", "top": "300px", "width": "120px" })
    );
    assert_eq!(pick_at(&guest, 260.0, 316.0), "save");

    let outlines =
        || guest.evaluate("() => document.querySelectorAll('[data-kangentic-inspector]').length");
    // No picture shows the outline. While two are taken, it stays away until both are done.
    run(&guest, HOLD_OUTLINE);
    run(&guest, HOLD_OUTLINE);
    assert_eq!(outlines(), 0);
    run(&guest, RELEASE_OUTLINE);
    hover();
    assert_eq!(outlines(), 0);
    run(&guest, RELEASE_OUTLINE);
    hover();
    assert_eq!(outlines(), 1);

    run(&guest, CLEAR_OUTLINE);
    assert_eq!(outlines(), 0);
}
