//! The Artifacts view of a task window: the overview, one artifact with its versions and notes, and what agents do to it meanwhile.
//! Without these tests the button can open nothing, Escape can close the whole window, a deletion can ask nothing, and an agent's
//! save can take the keyboard from whoever types.
use std::cell::Cell;

use serde_json::{Value, json};

use crate::app::settle_frames;
use crate::artifacts::{
    PROJECT, SESSION, TASK, TODO, add_style, agent_saves, agent_saves_version_4, agent_shows, card,
    card_title, click_card, designer, drop_files, end_build, kept_place, let_go_of_keyboard,
    mouse_button, move_task, of_task, one, open_board, open_board_with, open_task,
    open_todo_from_elsewhere, open_window, paste_text, pricing, push, release_notes, set_activity,
    set_designer, stub_viewer, two, viewer, window_params, zoom_presses,
};
use crate::board::toast_count_right_now;
use crate::expect::{expect, poll};
use crate::locator::{Click, Find, Locator, Role, Text, pattern};
use crate::page::Page;
use crate::runner::File;
use crate::steps::{pause, set_timeout};
use crate::values::{assert_matches, matches};

pub const FILE: File = File::free(&[
    (
        "Artifacts view > a task with no artifacts shows the empty view over the window body",
        empty_view,
    ),
    (
        "Artifacts view > the first open shows the intro card once, and Escape puts it away for good",
        intro_once,
    ),
    (
        "Artifacts view > each overview open copies again only a link Original with no version yet",
        copies_again_on_open,
    ),
    (
        "Artifacts view > a live link board opens the site in the task jar, and each way out copies the Original again once",
        live_link_board,
    ),
    (
        "Artifacts view > opening a link (#1470) > a click opens the link at once, and a copy that ends late moves nothing on screen",
        link_opens_at_once,
    ),
    (
        "Artifacts view > opening a link (#1470) > a second link opens while the first is still copied, and the first ending leaves it on screen",
        second_link,
    ),
    (
        "Artifacts view > opening a link (#1470) > a link that can't be opened shows its live page, and leaving it copies again only once the page has moved",
        link_not_opened,
    ),
    (
        "Artifacts view > opening a link (#1470) > the live page takes the keyboard only while the person has not moved it since the click",
        live_page_and_keyboard,
    ),
    (
        "Artifacts view > opening a link (#1470) > a copy that fails says why in place and can be tried again, and says it in a toast once left",
        link_copy_fails,
    ),
    (
        "Artifacts view > opening a link (#1470) > popped out: a late copy moves nothing, and Escape leaves the live page without closing the window",
        links_in_own_window,
    ),
    (
        "Artifacts view > opening a link (#1470) > a link pasted while a file is being brought in still opens, and the file that lands later stays a card",
        link_beside_a_file,
    ),
    (
        "Artifacts view > opening a link (#1470) > the mouse back button leaves a link being opened, and the forward button does not jump to the artifact left before",
        mouse_buttons_on_a_link,
    ),
    (
        "Artifacts view > opening a link (#1470) > a live page that goes with its window is not loaded again when the window reopens",
        live_page_goes_with_window,
    ),
    (
        "Artifacts view > opening a link (#1470) > a page an older build saved in a link's place has no picture, loads nothing, and a click tries the link",
        page_in_place_of_a_link,
    ),
    (
        "Artifacts view > an artifact opens on its newest version, and a version delete is confirmed",
        versions_and_delete,
    ),
    (
        "Artifacts view > images: a paste or a drop on the message box becomes a row with a thumbnail, sent by its path",
        images_in_a_message,
    ),
    (
        "Artifacts view > notes: a mark opens a field beside it, Enter adds the note, Escape drops only the mark, and Enter in the message field sends all",
        notes_and_marks,
    ),
    (
        "Artifacts view > the overview: a card shows its picture, its version and its age, New canvas opens a blank one, and a pasted link comes in",
        overview_cards,
    ),
    (
        "Artifacts view > New canvas stays in reach beside many artifacts with long names",
        new_canvas_in_reach,
    ),
    (
        "Artifacts view > the overview is a canvas: it opens fitted, zooms, pans, and a drag opens no card",
        overview_is_a_canvas,
    ),
    (
        "Artifacts view > the agent bar and the button's Designer badge: its state with the view closed and open, a slide open, a drag that every task remembers, then the task agent, then no agent",
        agent_bar_and_badge,
    ),
    (
        "Artifacts view > a window kept out of sight and shown again opens its canvas at the last place, not where the artifact was opened",
        hidden_window_keeps_place,
    ),
    (
        "Artifacts view > only the first show and a reload of the viewer page carry a place, a later save or Timeline pick carries none",
        which_shows_carry_a_place,
    ),
    (
        "Artifacts view > a send that takes a picture keeps the place the viewer returns, and a send whose view did not move has nothing to return",
        place_after_a_picture,
    ),
    (
        "Artifacts view > Open in new window takes the whole task, on the artifact, version and place on screen, and closing it reads the view back",
        open_in_new_window,
    ),
    (
        "Artifacts view > popped out on macOS: the header ends in no divider, since the system draws the window buttons",
        own_window_on_each_system,
    ),
    (
        "Artifacts view > popped out: the whole task opens on its Artifacts view, the button shows its agent and comes back, and Escape yields to the terminal",
        whole_task_in_own_window,
    ),
    (
        "Artifacts view > Delete previous versions and Delete artifact are confirmed and update the view",
        delete_previous_and_artifact,
    ),
    (
        "Artifacts view > Publish: the button names the version on screen, the button is the news, a failure toasts with Retry, and the card opens the page",
        publish,
    ),
    (
        "Artifacts view > a change that arrives by push moves the open view: a save, a picked delete, and a gone artifact",
        changes_from_outside,
    ),
    (
        "Artifacts view > a turn that ends with no save returns the chip to the newest version and says nothing",
        turn_without_a_save,
    ),
    (
        "Artifacts view > a move between two agent columns shows the terminal, and no other move switches",
        move_shows_terminal,
    ),
    (
        "Artifacts view > a pop-out from a form with unsaved edits asks first, and Save opens the window only after the save",
        pop_out_with_unsaved_edits,
    ),
    (
        "Artifacts view > an agent's first save opens an open task on it once typing stops, and the terminal keeps the keyboard",
        first_save_waits_for_typing,
    ),
    (
        "Artifacts view > an agent's first save opens over a view left on its empty overview",
        first_save_over_empty_view,
    ),
    (
        "Artifacts view > an agent's first save in a closed task opens no window, and the task opens on it",
        first_save_in_closed_task,
    ),
    (
        "Artifacts view > an agent's open moves a view already open to the artifact and version it names",
        agent_moves_open_view,
    ),
    (
        "Artifacts view > a version that is a PDF is handed to the PDF viewer, with nothing to mark it with",
        pdf_version,
    ),
    (
        "Artifacts view > the Timeline: the keys step through versions, Escape goes back, Enter and the canvas keep, and a new save waits",
        timeline,
    ),
    (
        "Artifacts view > Copy image: a card, a Timeline card and a board on the canvas each copy their own board, and Escape closes only the menu",
        copy_image,
    ),
    (
        "Artifacts view > a To Do task opens its artifacts over the edit form, and the form keeps what was typed",
        view_over_the_form,
    ),
    (
        "Artifacts view > a To Do task opens on its edit form whatever its saved view says, and only the chip or the button shows its artifacts",
        todo_opens_on_form,
    ),
    (
        "Artifacts view > an agent's first save for a To Do task leaves its open window on the form",
        first_save_leaves_form,
    ),
    (
        "Artifacts view > Escape with the focus on nothing leaves the Artifacts view and its task window open, and closes the window without it",
        escape_on_nothing,
    ),
    (
        "Artifacts view > the way back to the agent: Agent leads the corner pill and the overview, Ctrl+Shift+O toggles, a user toggle slides, and Play turns a lit tool off (#1489)",
        way_back_to_agent,
    ),
    (
        "Artifacts view > a view left open in the saved state opens flat, with no slide (#1489)",
        saved_view_opens_flat,
    ),
    (
        "Artifacts view > a press during the exit slide keeps the view, and a slide whose animationend never fires still closes on the fallback (#1489)",
        press_during_slide,
    ),
    (
        "Artifacts view > the window's terminal stays mounted under the view unless the view's drawer can hold the same session (#1489)",
        terminal_under_the_view,
    ),
    (
        "Artifacts view > the person's close of the view hands the keyboard to the agent terminal, by shortcut and by Agent (#1489)",
        close_hands_keyboard_back,
    ),
    (
        "Artifacts view > the canvas is sent the toggle and zoom combos: the effective ones, and none when the window does not hold the keys (#1489, #1523)",
        combos_for_the_canvas,
    ),
    (
        "Artifacts view > the person's open from under the edit form slides in, and an agent's first-save open does not (#1489)",
        who_opens_with_a_slide,
    ),
    (
        "Artifacts view > the right-hand views are exclusive: Artifacts closes Changes and the shell, and they close it",
        one_view_at_the_right,
    ),
    (
        "Artifacts view > Settings > Artifacts keeps the on Done choice across a reopen",
        on_done_setting,
    ),
    (
        "Artifacts view > main's ask to open Artifacts settings opens Settings on the Artifacts tab",
        settings_from_the_core,
    ),
    (
        "Artifacts view > Edit starts a build from the Original, v1 is drawn beside it, and the turn ending takes it away",
        edit_from_the_original,
    ),
    (
        "Artifacts view > the artifact name menu: open in the browser, Ctrl+click, a tip only while cut, dismissal, and a delete confirmed under it",
        name_menu,
    ),
]);

const WINDOW: &str = "task-detail-dialog";
const TITLE_BAR: &str = "task-detail-titlebar";
/// What the view covers.
const BODY: &str = "task-detail-body-slot";
/// The form of a task that has not started.
const FORM: &str = "task-detail-edit-scroll";
const POP_OUT: &str = "pop-out-button-task-detail";
const TOGGLE: &str = "artifacts-view-toggle";
const VIEW: &str = "artifacts-view";
const EMPTY: &str = "artifacts-view-empty";
const OVERVIEW: &str = "artifacts-view-overview";
const NEW_CANVAS: &str = "artifacts-view-new-canvas";
const CARD: &str = "artifacts-view-card";
const BACK: &str = "artifacts-view-back";
const NAME: &str = "artifacts-view-name";
const AGENT: &str = "artifacts-view-agent";
/// The version on screen, whose click opens the menu of versions.
const CHIP: &str = "artifact-version-chip";
const VERSIONS: &str = "artifact-version-menu";
const VERSION: &str = "artifact-version-row";
const VERSION_DELETE: &str = "artifact-version-delete";
const CONFIRM: &str = "artifact-delete-confirm";
const CONFIRM_YES: &str = "artifact-delete-confirm-confirm";
const CONFIRM_NO: &str = "artifact-delete-confirm-cancel";
const VIEWER: &str = "artifact-viewer-webview";
const DRAW: &str = "artifact-tool-draw";
const SELECT: &str = "artifact-tool-select";
const ZOOM: &str = "artifact-zoom-value";
const FIT_VIEW: &str = "artifact-fit-view";
const FIT_WIDTH: &str = "artifact-fit-width";
/// The message to the agent.
const FIELD: &str = "artifact-notes-input";
const NOTE: &str = "artifact-note";
const SENDING: &str = "artifact-notes-sending";
const SHOW_TIMELINE: &str = "artifacts-view-timeline";
const TIMELINE: &str = "artifact-timeline";
const SLIDER: &str = "artifact-timeline-slider";
const COPY_PICTURE: &str = "artifact-picture-menu-copy";
const PUBLISH: &str = "artifact-publish";

/// A picture for the card of the canvas.
const STILL: &str = "window.__mockArtifactStills = {
  'art-pricing': 'data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7',
};";

#[track_caller]
fn click(page: &Page, id: &str) {
    page.get_by_test_id(id).click();
}

/// Clicks an element where nothing else in it is.
#[track_caller]
fn click_at(page: &Page, id: &str, x: f64, y: f64) {
    page.get_by_test_id(id).click_with(Click {
        position: Some((x, y)),
        ..Click::default()
    });
}

#[track_caller]
fn expect_shown(page: &Page, id: &str) {
    expect(&page.get_by_test_id(id)).to_be_visible();
}

#[track_caller]
fn expect_count(page: &Page, id: &str, count: usize) {
    expect(&page.get_by_test_id(id)).to_have_count(count);
}

#[track_caller]
fn expect_gone(page: &Page, id: &str) {
    expect_count(page, id, 0);
}

/// The whole text.
#[track_caller]
fn expect_text(page: &Page, id: &str, text: impl Into<Text>) {
    expect(&page.get_by_test_id(id)).to_have_text(text);
}

#[track_caller]
fn expect_words(page: &Page, id: &str, words: &str) {
    expect(&page.get_by_test_id(id)).to_contain_text(words);
}

#[track_caller]
fn expect_attribute(page: &Page, id: &str, name: &str, value: &str) {
    expect(&page.get_by_test_id(id)).to_have_attribute(name, value);
}

#[track_caller]
fn expect_pressed(page: &Page, id: &str, is_pressed: bool) {
    let wanted = if is_pressed { "true" } else { "false" };
    expect_attribute(page, id, "aria-pressed", wanted);
}

/// Nobody can use the element, because something lies over it.
#[track_caller]
fn expect_inert(page: &Page, id: &str) {
    expect_attribute(page, id, "inert", "");
}

#[track_caller]
fn expect_usable(page: &Page, id: &str) {
    expect(&page.get_by_test_id(id))
        .not()
        .to_have_attribute("inert", "");
}

/// The view does not slide, or no more.
#[track_caller]
fn expect_view_stands(page: &Page) {
    expect(&page.get_by_test_id(VIEW))
        .not()
        .to_have_attribute("data-motion", pattern(".", ""));
}

fn versions(page: &Page) -> Locator {
    page.get_by_test_id(VERSION)
}

/// Chooses a version in its open menu.
#[track_caller]
fn pick_version(page: &Page, name: &str) {
    versions(page)
        .having_text(name)
        .get_by_role(&Role::of("menuitem"))
        .click();
}

fn failed_import(page: &Page) -> Locator {
    page.get_by_text("Couldn't bring it in")
}

/// The view of the open window, on the first artifact, with a stand-in for the page in the viewer.
#[track_caller]
fn open_canvas(page: &Page) {
    click(page, TOGGLE);
    page.get_by_test_id(CARD).first().click();
    stub_viewer(page);
}

fn background(element: &Locator) -> String {
    let color = element.evaluate("(element) => getComputedStyle(element).backgroundColor");
    color.as_str().unwrap_or_default().to_owned()
}

const NO_COLOR: &str = "rgba(0, 0, 0, 0)";

/// What a user dropped or linked.
fn original(kind: &str, url: Option<&str>) -> Value {
    let mut original = json!({
        "kind": kind, "file": "index.html", "bytes": 10, "savedAt": "2026-12-01T10:00:00.000Z",
    });
    if let Some(url) = url {
        original["url"] = json!(url);
    }
    original
}

/// An artifact with an Original and no version yet.
fn unsaved(id: &str, name: &str, original: &Value) -> Value {
    json!({
        "id": id, "taskId": TASK, "name": name, "kind": "page", "original": original,
        "versions": [], "nextVersion": 1,
        "createdAt": "2026-12-01T10:00:00.000Z", "updatedAt": "2026-12-01T10:00:00.000Z",
    })
}

/// How often the page asked to copy an Original again.
#[track_caller]
fn copies_again(page: &Page) -> usize {
    page.read("() => (window.__mockRetakeOriginalCalls ?? []).length", ())
}

/// The artifacts whose Original it asked for.
#[track_caller]
fn copied_again(page: &Page) -> Vec<String> {
    page.read(
        "() => (window.__mockRetakeOriginalCalls ?? []).map((call) => call.artifactId)",
        (),
    )
}

fn empty_view() {
    set_timeout(30_000);
    let page = open_task(&json!({}), &[]);
    click(&page, TOGGLE);
    expect_shown(&page, EMPTY);
    expect_inert(&page, BODY);
    a_file_for_a_host(&page);

    // A file of a kind that nothing can draw is taken too, as an artifact of its own.
    drop_files(
        &page.get_by_test_id("artifacts-view-drop-zone"),
        &json!([["Release bundle.zip", [0x50, 0x4b, 0x03, 0x04], ""]]),
    );
    expect_gone(&page, EMPTY);
    expect_words(&page, NAME, "Release bundle");
    expect(&failed_import(&page)).to_have_count(0);

    // Of several files at once all are added, and the overview stays.
    click(&page, BACK);
    let cards = page.get_by_test_id(CARD);
    expect(&cards).to_have_count(1);
    drop_files(
        &cards.first(),
        &json!([
            ["Orders.csv", [0x41], ""],
            ["Notes.md", [0x41], ""],
            ["Logo.png", [0x41], ""],
        ]),
    );
    expect(&cards).to_have_count(4);
    for name in ["Orders", "Notes", "Logo"] {
        expect(&cards.having_text(name)).to_have_count(1);
    }
}

/// A file that goes to another computer shows how much has crossed. Cancel keeps nothing and says nothing.
fn a_file_for_a_host(page: &Page) {
    page.evaluate("() => { window.__mockArtifactImportToHost = { totalBytes: 8 * 1024 * 1024 }; }");
    drop_files(
        &page.get_by_test_id("artifacts-view-drop-zone"),
        &json!([["Walkthrough.mp4", [0, 0, 0, 0x18], ""]]),
    );
    let progress = page.get_by_test_id("artifacts-view-import-progress");
    let bar = progress.get_by_role(&Role::of("progressbar"));
    // 2 MB of the 8.
    let crossed = (2 * 1024 * 1024).to_string();
    expect(&progress).to_contain_text("Walkthrough.mp4");
    expect(&progress).to_contain_text("sent to the host");
    expect(&bar).to_have_attribute("aria-valuenow", crossed.as_str());

    // The view can close in the middle of it, and finds it still going.
    click(page, TOGGLE);
    expect_gone(page, VIEW);
    click(page, TOGGLE);
    expect(&progress).to_contain_text("Walkthrough.mp4");
    expect(&bar).to_have_attribute("aria-valuenow", crossed);

    click(page, "artifacts-view-import-cancel");
    expect(&progress).to_have_count(0);
    expect_shown(page, EMPTY);
    expect(&failed_import(page)).to_have_count(0);
    page.evaluate("() => { window.__mockArtifactImportToHost = null; }");
}

fn intro_once() {
    set_timeout(30_000);
    let unseen = "window.__mockConfigOverrides = { artifactsIntroSeen: false };";
    let page = open_board_with(&json!({}), &json!({}), &[unseen], &[]);
    click_card(&page, TASK);
    page.get_by_test_id(WINDOW).wait_visible(5_000);
    click(&page, TOGGLE);
    expect_shown(&page, "artifacts-intro-card");
    expect(&page.get_by_test_id("artifacts-intro-dismiss")).to_be_focused();

    // Who closes a notice has not clicked beside the card, which would put it away for good.
    page.evaluate(
        "() => {
          window.__zustandStores.toast.getState().addToast({
            title: 'Update ready', message: 'Version 9.9.9 is ready.', persistent: true,
          });
        }",
    );
    click(&page, "toast-dismiss");
    poll(|| toast_count_right_now(&page, "")).to_be(0);
    expect_shown(&page, "artifacts-intro-card");

    // Escape takes the card and nothing else.
    page.press("Escape");
    expect_gone(&page, "artifacts-intro");
    expect_shown(&page, WINDOW);
    poll(|| {
        page.evaluate("async () => (await window.electronAPI.config.get()).artifactsIntroSeen")
    })
    .to_be(true);

    click(&page, TOGGLE);
    click(&page, TOGGLE);
    expect_shown(&page, VIEW);
    expect_gone(&page, "artifacts-intro");

    // It is kept for this computer, and not for the project.
    let seen = page.evaluate(
        "async () => {
          const { config } = window.electronAPI;
          return {
            computer: (await config.getGlobal()).artifactsIntroSeen,
            project: (await config.getProjectOverridesByPath('/mock/artifacts-view'))?.artifactsIntroSeen ?? null,
          };
        }",
    );
    assert_eq!(seen["computer"], true);
    assert_eq!(seen["project"], Value::Null);

    // A press on the card keeps it, and one on the dim beside it puts it away for good.
    page.evaluate(
        "async () => {
          await window.electronAPI.config.set({ artifactsIntroSeen: false });
          await window.__zustandStores.config.getState().loadConfig();
        }",
    );
    expect(&page.get_by_test_id("artifacts-intro-dismiss")).to_be_focused();
    page.locator("#artifacts-intro-title").click();
    settle_frames(&page, 2);
    expect_shown(&page, "artifacts-intro-card");
    let dim = page.get_by_test_id("artifacts-intro").bounding_box();
    let beside = (dim.x + 8.0, dim.y + dim.height / 2.0);
    let on_dim = page.evaluate_with(
        "([x, y]) => document.elementFromPoint(x, y)?.getAttribute('data-testid')",
        beside,
    );
    assert_eq!(on_dim, "artifacts-intro");
    page.mouse_click(beside.0, beside.1);
    expect_gone(&page, "artifacts-intro");
    expect_shown(&page, VIEW);
    poll(|| {
        page.evaluate("async () => (await window.electronAPI.config.get()).artifactsIntroSeen")
    })
    .to_be(true);

    // The card goes also when the file of the settings cannot be written.
    page.evaluate(
        "async () => {
          await window.electronAPI.config.set({ artifactsIntroSeen: false });
          await window.__zustandStores.config.getState().loadConfig();
          window.__mockConfigSetPersisted = false;
        }",
    );
    expect_shown(&page, "artifacts-intro-card");
    click(&page, "artifacts-intro-dismiss");
    expect_gone(&page, "artifacts-intro");
    expect_shown(&page, VIEW);
}

fn copies_again_on_open() {
    set_timeout(30_000);
    let mut frozen = unsaved(
        "art-frozen",
        "Pricing",
        &original("web", Some("https://example.com/pricing")),
    );
    frozen["versions"] =
        json!([{ "number": 1, "savedAt": "2026-12-02T10:00:00.000Z", "bytes": 10 }]);
    frozen["nextVersion"] = json!(2);
    let sign_in = original("web", Some("https://example.com/checkout"));
    let page = open_task(
        &of_task(&[
            unsaved("art-signin", "Checkout", &sign_in),
            frozen,
            unsaved("art-dropped", "Mock", &original("image", None)),
        ]),
        &[],
    );
    click(&page, TOGGLE);
    expect_count(&page, CARD, 3);
    poll(|| page.evaluate("() => window.__mockRetakeOriginalCalls ?? []")).to_be(json!([
        { "taskId": TASK, "artifactId": "art-signin", "projectId": PROJECT }
    ]));

    // The link is copied once more when the view opens again. A press while it slides out would only turn it back.
    click(&page, TOGGLE);
    expect_gone(&page, VIEW);
    click(&page, TOGGLE);
    poll(|| copied_again(&page)).to_be(["art-signin", "art-signin"]);
}

/// The number of the page of the live link.
const GUEST: u32 = 4242;
const LIVE: &str = "artifact-live-link";
const LIVE_CHIP: &str = "artifact-live-link-chip";
const LIVE_PAGE: &str = "artifact-live-link-webview";
/// The cookies of the task. Those of the viewer are others.
const JAR: &str = "persist:kng-projartifactsview-taskart";

fn live_link_board() {
    set_timeout(45_000);
    let checkout = original("web", Some("https://example.com/checkout"));
    let page = open_task(
        &of_task(&[unsaved("art-signin", "Checkout", &checkout)]),
        &[],
    );
    click(&page, TOGGLE);
    poll(|| copies_again(&page)).to_be(1);
    page.get_by_test_id(CARD).first().click();
    page.get_by_test_id(VIEWER).wait_attached(30_000);
    stub_viewer(&page);

    // Escape in the page itself. That of another page is not meant.
    go_live(&page);
    poll(|| page.evaluate("() => window.__mockLiveLinkGuests ?? []")).to_be(json!([GUEST]));
    escape_in_guest(&page, 7);
    expect_shown(&page, LIVE);
    escape_in_guest(&page, GUEST);
    expect_gone(&page, LIVE);
    poll(|| copies_again(&page)).to_be(2);
    poll(|| viewer(&page, "setLiveCalls")).to_be(1);

    go_live(&page);
    click(&page, LIVE_CHIP);
    expect_gone(&page, LIVE);
    poll(|| copies_again(&page)).to_be(3);

    // A press beside the page.
    go_live(&page);
    page.evaluate(
        "() => { document.body.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true })); }",
    );
    expect_gone(&page, LIVE);
    poll(|| copies_again(&page)).to_be(4);

    // Escape in the app leaves the task window open.
    go_live(&page);
    page.get_by_test_id(LIVE_CHIP).focus();
    page.press("Escape");
    expect_gone(&page, LIVE);
    expect_shown(&page, WINDOW);
    poll(|| copies_again(&page)).to_be(5);

    copy_lands_while_live(&page);
    back_and_forward_while_live(&page);
}

/// Starts the live board, and gives its page a number.
#[track_caller]
fn go_live(page: &Page) {
    push(page, &json!({ "type": "live", "board": 0 }));
    expect_shown(page, LIVE);
    expect_attribute(page, LIVE_PAGE, "src", "https://example.com/checkout");
    expect_attribute(page, LIVE_PAGE, "partition", JAR);
    page.evaluate_with(
        r#"(guest) => {
          const element = document.querySelector('[data-testid="artifact-live-link-webview"]');
          element.getWebContentsId = () => guest;
          element.dispatchEvent(new Event('dom-ready'));
        }"#,
        GUEST,
    );
}

#[track_caller]
fn escape_in_guest(page: &Page, guest: u32) {
    page.evaluate_with("(guest) => { window.__mockLiveLinkEscape(guest); }", guest);
}

#[track_caller]
fn shows(page: &Page) -> u64 {
    page.read("() => window.__viewerStub.shows", ())
}

/// A copy that an earlier end asked for is drawn only after the live board is left, because drawing it would end that board.
fn copy_lands_while_live(page: &Page) {
    // First the copy of the last end has to be drawn.
    let mut settled = None;
    poll(|| {
        let now = Some(shows(page));
        let is_same = now == settled;
        settled = now;
        is_same
    })
    .pauses(&[300])
    .to_be(true);
    let settled = settled.unwrap_or_default();
    go_live(page);

    let list_calls = || -> u64 { page.read("() => window.__mockLocalArtifactListCalls ?? 0", ()) };
    let listed_before = list_calls();
    page.evaluate_with(
        "([task, project]) => window.electronAPI.localArtifacts.retakeOriginal(task, 'art-signin', project)",
        [TASK, PROJECT],
    );
    poll(|| copies_again(page)).to_be(6);
    // The list is read again, and two frames later the view has drawn what it holds.
    poll(list_calls).until(|calls| *calls > listed_before);
    settle_frames(page, 2);
    assert_eq!(
        shows(page),
        settled,
        "the copy was drawn over the live board"
    );
    expect_shown(page, LIVE);
    click(page, LIVE_CHIP);
    expect_gone(page, LIVE);
    poll(|| shows(page)).until(|shows| *shows > settled);
}

/// The page of a live link takes the mouse, so the core tells of its back and forward buttons.
#[track_caller]
fn press_in_guest(page: &Page, guest: u32, button: &str) {
    page.evaluate_with(
        "([guest, button]) => {
          const at = Date.now();
          window.__mockBrowser.emitGuestMouseButton(guest, button, 'down', at);
          window.__mockBrowser.emitGuestMouseButton(guest, button, 'up', at + 40);
        }",
        json!([guest, button]),
    );
}

/// The mouse's back button first goes through the history of the page, and then leaves it.
fn back_and_forward_while_live(page: &Page) {
    let went_back = || page.evaluate("() => window.__livePagesBack");
    let went_forward = || page.evaluate("() => window.__livePagesForward");
    go_live(page);
    page.evaluate(
        r#"() => {
          window.__livePagesBack = 0;
          window.__livePagesForward = 0;
          window.__liveCanGoForward = false;
          Object.assign(document.querySelector('[data-testid="artifact-live-link-webview"]'), {
            canGoBack: () => window.__livePagesBack === 0,
            goBack: () => { window.__livePagesBack += 1; },
            canGoForward: () => window.__liveCanGoForward,
            goForward: () => { window.__livePagesForward += 1; },
          });
        }"#,
    );
    // There is nothing to go forward to yet, and the page stays.
    press_in_guest(page, GUEST, "forward");
    expect_shown(page, LIVE);
    assert_eq!(went_forward(), 0);
    page.evaluate("() => { window.__liveCanGoForward = true; }");
    // A press in another page is not meant.
    press_in_guest(page, 7, "forward");
    assert_eq!(went_forward(), 0);
    press_in_guest(page, GUEST, "forward");
    poll(went_forward).to_be(1);
    expect_shown(page, LIVE);

    // On the app's own chip the button is not for the page.
    page.evaluate(
        r#"() => {
          document.querySelector('[data-testid="artifact-live-link-chip"]')
            ?.dispatchEvent(new PointerEvent('pointerdown', { button: 3, bubbles: true }));
        }"#,
    );
    expect_shown(page, LIVE);
    assert_eq!(went_back(), 0);
    press_in_guest(page, 7, "back");
    assert_eq!(went_back(), 0);
    press_in_guest(page, GUEST, "back");
    poll(went_back).to_be(1);
    expect_shown(page, LIVE);
    press_in_guest(page, GUEST, "back");
    expect_gone(page, LIVE);
    assert_eq!(went_back(), 1);
    expect_shown(page, WINDOW);
}

const LINKS: &str = include_str!("seeds/artifacts_view_links.js");
const FIRST: &str = "https://example.com/first";
const SECOND: &str = "https://example.com/second";
/// The place of a link while its copy is made.
const OPENING: &str = "artifact-link-opening";
const OPENING_NAME: &str = "artifact-link-opening-name";
const SPINNER: &str = "artifact-link-spinner";
const LINK_BUSY: &str = "artifacts-view-link-card-busy";
const CARD_AGE: &str = "artifact-card-age";
const CARD_STILL: &str = "artifact-card-still";
/// What covers a live page until it has loaded.
const LIVE_COVER: &str = "artifact-live-link-loading";

/// The overview of the task that has the two links, and these artifacts.
#[track_caller]
fn open_links(artifacts: &Value) -> Page {
    let page = open_task(artifacts, &[LINKS]);
    click(&page, TOGGLE);
    expect_shown(&page, OVERVIEW);
    page
}

fn link_card(page: &Page, url: &str) -> Locator {
    page.locator(&format!(
        r#"[data-testid="artifacts-view-link-card"][data-artifact-url="{url}"]"#
    ))
}

/// Holds back the copy of a link until `release`.
#[track_caller]
fn hold(page: &Page, url: &str) {
    page.evaluate_with(
        "(link) => {
          window.__openLinkGates = window.__openLinkGates ?? {};
          const gate = new Promise((resolve) => { window.__openLinkGates[link] = resolve; });
          window.__mockLinkCopies = { ...window.__mockLinkCopies, [link]: { gate } };
        }",
        url,
    );
}

/// Says how the next copy of a link ends: `{}`, `{ failure }` or `{ unopened }`.
#[track_caller]
fn plan(page: &Page, url: &str, ending: &Value) {
    page.evaluate_with(
        "([link, ending]) => {
          window.__mockLinkCopies = { ...window.__mockLinkCopies, [link]: ending };
        }",
        json!([url, ending]),
    );
}

/// Lets the copy that was held back end like this.
#[track_caller]
fn release(page: &Page, url: &str, ending: &Value) {
    page.evaluate_with(
        "([link, ending]) => {
          window.__mockLinkCopies = { ...window.__mockLinkCopies, [link]: ending };
          window.__openLinkGates[link]();
        }",
        json!([url, ending]),
    );
}

/// The links that the page asked to copy, in their order.
#[track_caller]
fn copies_asked(page: &Page) -> Vec<String> {
    page.read(
        "() => (window.__mockSnapshotOriginalCalls ?? []).map((call) => call.url)",
        (),
    )
}

/// How many artifacts the task has.
#[track_caller]
fn listed(page: &Page) -> usize {
    page.read(
        "async ([task, project]) => (await window.electronAPI.localArtifacts.list(task, project)).length",
        [TASK, PROJECT],
    )
}

/// Events of the live page, each with its `name` and what else it says.
#[track_caller]
fn live_page_says(page: &Page, events: &Value) {
    page.get_by_test_id(LIVE_PAGE).evaluate_with(
        "(element, events) => {
          for (const { name, ...details } of events) {
            element.dispatchEvent(Object.assign(new Event(name), details));
          }
        }",
        events,
    );
}

/// The live page has loaded, and at once says what comes `later`.
#[track_caller]
fn live_page_loads(page: &Page, later: &[Value]) {
    let mut events = loaded().to_vec();
    events.extend_from_slice(later);
    live_page_says(page, &json!(events));
}

/// What a page says that has loaded. A sign-in ends in the same once more.
fn loaded() -> [Value; 2] {
    [
        json!({ "name": "did-navigate" }),
        json!({ "name": "did-stop-loading" }),
    ]
}

/// The cover over a live page goes by itself after 3 seconds, and the wait for its cookies ends then too. This keeps those two timers
/// from ringing, so that no slow computer lifts the cover early.
#[track_caller]
fn hold_cover(page: &Page) {
    page.evaluate(
        "() => {
          const held = new Map();
          window.__coverCap = { held, hold: true };
          let nextId = -1;
          const realSetTimeout = window.setTimeout.bind(window);
          const realClearTimeout = window.clearTimeout.bind(window);
          window.setTimeout = (callback, delay, ...rest) => {
            if (window.__coverCap.hold && delay === 3000) {
              nextId -= 1;
              held.set(nextId, callback);
              return nextId;
            }
            return realSetTimeout(callback, delay, ...rest);
          };
          window.clearTimeout = (id) => {
            if (typeof id === 'number' && held.delete(id)) return;
            realClearTimeout(id);
          };
        }",
    );
}

/// Rings them now, and says how many there were.
#[track_caller]
fn release_cover(page: &Page) -> usize {
    page.read(
        "() => {
          const state = window.__coverCap;
          state.hold = false;
          const callbacks = [...state.held.values()];
          state.held.clear();
          for (const callback of callbacks) callback();
          return callbacks.length;
        }",
        (),
    )
}

fn link_opens_at_once() {
    set_timeout(45_000);
    let page = open_links(&json!({}));

    // While it loads there is its name, and nothing that needs the copy.
    hold(&page, FIRST);
    link_card(&page, FIRST).click();
    expect_shown(&page, SPINNER);
    expect_text(&page, OPENING_NAME, "First page");
    for id in [
        "artifacts-view-edit",
        "artifact-viewer-frame",
        ZOOM,
        SHOW_TIMELINE,
        PUBLISH,
    ] {
        expect_gone(&page, id);
    }
    // The way back to the agent needs no copy.
    expect_shown(&page, AGENT);

    click(&page, BACK);
    expect_shown(&page, OVERVIEW);
    let card = link_card(&page, FIRST);
    expect(&card.get_by_test_id(LINK_BUSY)).to_be_visible();
    expect(&page.get_by_test_id(NEW_CANVAS)).to_be_enabled();

    // The copy that ends now is kept, and the overview stays.
    release(&page, FIRST, &json!({}));
    expect(&card.get_by_test_id(CARD_AGE)).to_be_visible();
    expect(&card.get_by_test_id(LINK_BUSY)).to_have_count(0);
    expect_shown(&page, OVERVIEW);
    expect_gone(&page, OPENING);
}

fn second_link() {
    set_timeout(45_000);
    let page = open_links(&json!({}));
    hold(&page, FIRST);
    link_card(&page, FIRST).click();
    expect_shown(&page, SPINNER);
    click(&page, BACK);

    // The second one opens, and then its copy in the same place.
    hold(&page, SECOND);
    link_card(&page, SECOND).click();
    expect_text(&page, OPENING_NAME, "Second page");
    release(&page, SECOND, &json!({}));
    expect_words(&page, NAME, "Second page");
    expect_gone(&page, OPENING);

    // The first one is saved. The list with it has arrived, so a jump to it would show by now.
    release(&page, FIRST, &json!({}));
    poll(|| listed(&page)).to_be(2);
    settle_frames(&page, 2);
    expect_words(&page, NAME, "Second page");
}

fn link_not_opened() {
    set_timeout(45_000);
    let page = open_links(&json!({}));
    plan(&page, FIRST, &json!({ "unopened": true }));
    hold_cover(&page);

    // Its live page comes, and nothing is saved.
    link_card(&page, FIRST).click();
    expect_shown(&page, LIVE);
    expect_attribute(&page, LIVE_PAGE, "src", FIRST);
    expect_attribute(&page, LIVE_PAGE, "partition", JAR);
    assert_eq!(listed(&page), 0);

    cover_until_loaded(&page);
    leave_unmoved_page(&page);
    leave_moved_page(&page);
    cover_goes_by_itself(&page);

    // After a sign-in, the end of it shows the spinner and then the copy.
    link_card(&page, FIRST).click();
    expect_shown(&page, LIVE);
    live_page_loads(&page, &loaded());
    hold(&page, FIRST);
    click(&page, LIVE_CHIP);
    expect_gone(&page, LIVE);
    expect_shown(&page, SPINNER);
    release(&page, FIRST, &json!({}));
    expect_words(&page, NAME, "First page");
    assert_eq!(listed(&page), 1);
}

/// The app covers the page until it has loaded, so that nobody sees a white box.
fn cover_until_loaded(page: &Page) {
    expect_shown(page, LIVE_COVER);
    // The page writes its address anew and loads a frame. Neither lifts the cover, and neither is a move by the user.
    live_page_says(
        page,
        &json!([
            { "name": "did-navigate" },
            { "name": "did-navigate-in-page", "isMainFrame": true },
            { "name": "did-frame-navigate", "isMainFrame": false },
        ]),
    );
    expect_shown(page, LIVE_COVER);
    live_page_says(page, &json!([{ "name": "did-stop-loading" }]));
    expect_gone(page, LIVE_COVER);
    // A frame that moves inside the page is not the page.
    live_page_says(
        page,
        &json!([{ "name": "did-navigate-in-page", "isMainFrame": false }]),
    );
}

fn leave_unmoved_page(page: &Page) {
    // Held, so that a copy which should not be asked for would show its spinner.
    hold(page, FIRST);
    page.press("Escape");
    expect_shown(page, OVERVIEW);
    assert_eq!(copies_asked(page), [FIRST]);
    expect_gone(page, LIVE);
    expect_shown(page, WINDOW);
    expect(&link_card(page, FIRST).get_by_test_id(CARD_AGE)).to_have_count(0);
    assert_eq!(listed(page), 0);
}

/// A page that moved is copied once more as it is left. This one still cannot be opened, so the overview comes.
fn leave_moved_page(page: &Page) {
    plan(page, FIRST, &json!({ "unopened": true }));
    link_card(page, FIRST).click();
    expect_shown(page, LIVE);
    live_page_loads(
        page,
        &[json!({ "name": "did-navigate-in-page", "isMainFrame": true })],
    );
    page.press("Escape");
    expect_shown(page, OVERVIEW);
    expect_gone(page, LIVE);
    assert_eq!(copies_asked(page), [FIRST; 3]);
    assert_eq!(listed(page), 0);

    // A form for a sign-in can be in a frame, so after the page has loaded a frame counts too.
    link_card(page, FIRST).click();
    expect_shown(page, LIVE);
    live_page_loads(
        page,
        &[json!({ "name": "did-frame-navigate", "isMainFrame": false })],
    );
    page.press("Escape");
    expect_shown(page, OVERVIEW);
    expect_gone(page, LIVE);
    assert_eq!(copies_asked(page), [FIRST; 5]);
}

/// A page can go on loading and never say that it has ended.
fn cover_goes_by_itself(page: &Page) {
    link_card(page, FIRST).click();
    expect_shown(page, LIVE);
    expect_shown(page, LIVE_COVER);
    live_page_says(page, &json!([{ "name": "did-navigate" }]));
    expect_shown(page, LIVE_COVER);
    assert!(release_cover(page) > 0, "no timer waited for the cover");
    expect_gone(page, LIVE_COVER);
    // Nothing moved the page, so only the click asked for a copy.
    page.press("Escape");
    expect_shown(page, OVERVIEW);
    assert_eq!(copies_asked(page), [FIRST; 6]);
}

/// Lets the live page be ready, and counts how often the app gave it the keyboard.
#[track_caller]
fn focuses_of_live_page(page: &Page) -> Value {
    page.get_by_test_id(LIVE_PAGE).evaluate(
        "(element) => {
          window.__liveFocuses = 0;
          element.getWebContentsId = () => 77;
          element.focus = () => { window.__liveFocuses += 1; };
          element.dispatchEvent(new Event('dom-ready'));
          return window.__liveFocuses;
        }",
    )
}

fn live_page_and_keyboard() {
    set_timeout(45_000);
    let page = open_links(&json!({}));
    plan(&page, FIRST, &json!({ "unopened": true }));
    link_card(&page, FIRST).click();
    expect_shown(&page, LIVE);
    assert_eq!(focuses_of_live_page(&page), 1);
    click(&page, LIVE_CHIP);
    expect_shown(&page, OVERVIEW);

    // Now somebody writes elsewhere before the page comes.
    hold(&page, SECOND);
    link_card(&page, SECOND).click();
    expect_shown(&page, SPINNER);
    page.evaluate(
        "() => {
          const field = document.createElement('textarea');
          document.body.append(field);
          field.focus();
        }",
    );
    release(&page, SECOND, &json!({ "unopened": true }));
    expect_shown(&page, LIVE);
    assert_eq!(focuses_of_live_page(&page), 0);
}

fn link_copy_fails() {
    set_timeout(45_000);
    let page = open_links(&json!({}));
    let reason = "claude.ai did not show this canvas's boards in time.";

    // While somebody looks at it, the reason is in the view and in no notice.
    plan(&page, FIRST, &json!({ "failure": reason }));
    link_card(&page, FIRST).click();
    expect_words(&page, "artifact-link-failure", reason);
    assert_eq!(toast_count_right_now(&page, ""), 0);

    hold(&page, FIRST);
    click(&page, "artifact-link-retry");
    expect_shown(&page, SPINNER);
    release(&page, FIRST, &json!({}));
    expect_words(&page, NAME, "First page");

    // After somebody went back it is a notice, and the overview stays.
    click(&page, BACK);
    hold(&page, SECOND);
    link_card(&page, SECOND).click();
    expect_shown(&page, SPINNER);
    click(&page, BACK);
    release(&page, SECOND, &json!({ "failure": reason }));
    expect(&failed_import(&page)).to_be_visible();
    expect_shown(&page, OVERVIEW);
}

/// How often the page asked to close its window.
#[track_caller]
fn window_closes(page: &Page) -> Value {
    page.evaluate("() => window.__windowCloses")
}

fn links_in_own_window() {
    set_timeout(45_000);
    let params = window_params(&[("artifactsView", json!(true))]);
    let page = open_window(&json!({}), &params, &[], &[LINKS]);
    expect_shown(&page, OVERVIEW);

    hold(&page, FIRST);
    link_card(&page, FIRST).click();
    expect_shown(&page, SPINNER);
    click(&page, BACK);
    link_card(&page, SECOND).click();
    expect_words(&page, NAME, "Second page");
    release(&page, FIRST, &json!({ "unopened": true }));
    settle_frames(&page, 2);
    expect_words(&page, NAME, "Second page");

    // The live page, left by Escape, and then again with a sign-in.
    click(&page, BACK);
    link_card(&page, FIRST).click();
    expect_shown(&page, LIVE);
    page.press("Escape");
    expect_shown(&page, OVERVIEW);
    assert_eq!(window_closes(&page), 0, "Escape closed the window");
    link_card(&page, FIRST).click();
    expect_shown(&page, LIVE);
    live_page_loads(&page, &loaded());
    plan(&page, FIRST, &json!({}));
    click(&page, LIVE_CHIP);
    expect_words(&page, NAME, "First page");
}

fn link_beside_a_file() {
    set_timeout(45_000);
    let page = open_links(&json!({}));
    // The mock then holds the file back until it is told to finish.
    page.evaluate("() => { window.__mockArtifactImportToHost = { totalBytes: 1000 }; }");
    hold(&page, FIRST);

    drop_files(
        &page.get_by_test_id(OVERVIEW),
        &json!([["brief.txt", [0x78], "text/plain"]]),
    );
    poll(|| page.evaluate("() => typeof window.__mockFinishArtifactImport")).to_be("function");
    paste_text(&page, FIRST);
    expect_shown(&page, SPINNER);
    expect_text(&page, OPENING_NAME, "First page");

    // The list with the file has arrived, so a jump to it would show by now.
    page.evaluate("() => { window.__mockFinishArtifactImport(); }");
    poll(|| listed(&page)).to_be(1);
    settle_frames(&page, 2);
    expect_shown(&page, SPINNER);
    expect_gone(&page, NAME);
    click(&page, BACK);
    expect_shown(&page, OVERVIEW);
    expect_count(&page, CARD, 1);
    expect_words(&page, CARD, "brief");
}

fn mouse_buttons_on_a_link() {
    set_timeout(45_000);
    let page = open_links(&one());
    let opening = page.get_by_test_id(OPENING);
    // An artifact that was left before, so that the button for forward has somewhere to go.
    page.get_by_test_id(CARD).first().click();
    expect_shown(&page, CHIP);
    click(&page, BACK);
    expect_shown(&page, OVERVIEW);

    hold(&page, FIRST);
    link_card(&page, FIRST).click();
    expect_shown(&page, SPINNER);
    mouse_button(&opening, 4);
    settle_frames(&page, 2);
    expect_shown(&page, SPINNER);
    expect_gone(&page, CHIP);

    mouse_button(&opening, 3);
    expect_shown(&page, OVERVIEW);
    expect(&opening).to_have_count(0);

    // The link did not take the place of the artifact.
    mouse_button(&page.get_by_test_id(OVERVIEW), 4);
    expect_shown(&page, CHIP);
}

fn live_page_goes_with_window() {
    set_timeout(45_000);
    let page = open_links(&json!({}));
    plan(&page, FIRST, &json!({ "unopened": true }));
    link_card(&page, FIRST).click();
    expect_shown(&page, LIVE);

    // By the keyboard, because a press of the mouse beside the page would leave it first.
    page.get_by_test_id("task-detail-close").focus();
    page.press("Enter");
    expect_gone(&page, WINDOW);

    click_card(&page, TASK);
    page.get_by_test_id(WINDOW).wait_visible(5_000);
    expect_shown(&page, OVERVIEW);
    expect_gone(&page, LIVE);
    expect_gone(&page, OPENING);
}

/// An older version of the app could save something else, such as a page for a sign-in, as the copy of a link.
fn page_in_place_of_a_link() {
    set_timeout(45_000);
    let pasted = "https://example.com/pasted";
    let stand_in = |url: &str| {
        let mut original = original("web", Some(url));
        original["standIn"] = json!(true);
        original
    };
    let page = open_links(&of_task(&[
        unsaved("art-old", "Page not found", &stand_in(FIRST)),
        unsaved("art-good", "Second page", &original("web", Some(SECOND))),
        // No link of the task has this address, so it has a card of its own.
        unsaved("art-pasted", "Sign in", &stand_in(pasted)),
    ]));

    // The good copy is taken again. Once it is, the old ones had their turn and were passed over.
    poll(|| copied_again(&page)).to_be(["art-good"]);
    expect(&link_card(&page, SECOND).get_by_test_id(LINK_BUSY)).to_have_count(0);
    assert_eq!(copies_asked(&page), Vec::<String>::new());
    let old = link_card(&page, FIRST);
    expect(&old.get_by_test_id(CARD_AGE)).to_have_count(0);
    expect(&old.get_by_test_id(CARD_STILL)).to_have_count(0);

    old.click();
    expect_shown(&page, NAME);
    assert_eq!(copies_asked(&page), [FIRST]);
    // The copy goes where the old one was, and no second artifact comes.
    assert_eq!(listed(&page), 3);

    click(&page, BACK);
    let own = page.get_by_test_id(CARD);
    expect(&own).to_contain_text("Sign in");
    expect(&own.get_by_test_id(CARD_AGE)).to_have_count(0);
    expect(&own.get_by_test_id(CARD_STILL)).to_have_count(0);
    own.click();
    expect_words(&page, NAME, "Sign in");
    assert_eq!(copies_asked(&page), [FIRST, pasted]);
    assert_eq!(listed(&page), 3);
}

fn versions_and_delete() {
    set_timeout(45_000);
    let page = open_task(&one(), &[]);
    click(&page, TOGGLE);
    let cards = page.get_by_test_id(CARD);
    expect(&cards).to_have_count(1);
    expect(&cards.first()).to_contain_text("Pricing page");
    expect(&cards.first()).to_contain_text("v3");

    // Nobody has left an artifact yet, so the mouse's button for forward opens nothing.
    mouse_button(&page.get_by_test_id(OVERVIEW), 4);
    cards.first().click();
    expect_text(&page, CHIP, "v3");

    menu_outside_the_window(&page);
    version_on_screen_is_marked(&page);
    delete_asks_first(&page);

    click(&page, BACK);
    expect_shown(&page, OVERVIEW);

    // The mouse's back button does the same over the bar, and the right one does not.
    page.get_by_test_id(CARD).first().click();
    let chip = page.get_by_test_id(CHIP);
    expect(&chip).to_be_visible();
    mouse_button(&chip, 2);
    expect(&chip).to_be_visible();
    mouse_button(&chip, 3);
    expect_shown(&page, OVERVIEW);

    // Forward goes into the artifact again, however it was left.
    let overview = page.get_by_test_id(OVERVIEW);
    for by_button in [false, true] {
        if by_button {
            click(&page, BACK);
        }
        expect(&overview).to_be_visible();
        mouse_button(&overview, 4);
        expect(&chip).to_be_visible();
    }
    // From an open artifact it goes nowhere.
    mouse_button(&chip, 4);
    expect(&chip).to_be_visible();
}

/// Inside the window the menu would be cut off. Escape closes the menu alone.
fn menu_outside_the_window(page: &Page) {
    click(page, CHIP);
    let menu = page.get_by_test_id(VERSIONS);
    expect(&menu).to_be_visible();
    expect(&menu.get_by_test_id(VERSION)).to_have_count(3);
    let is_inside = menu
        .evaluate(r#"(element) => Boolean(element.closest('[data-testid="task-detail-dialog"]'))"#);
    assert_eq!(is_inside, false, "the menu is inside the window");
    page.press("Escape");
    expect(&menu).to_have_count(0);
    expect_shown(page, WINDOW);
}

/// How solid a color is, as `rgb()`, `rgba()` or a form with ` / alpha` says it.
fn alpha_of(color: &str) -> f64 {
    let inside = color.trim_end_matches(')');
    let parts: Vec<&str> = inside.split(',').collect();
    let alpha = if let Some((_, alpha)) = inside.rsplit_once('/') {
        alpha
    } else if let [_, _, _, alpha] = parts[..] {
        alpha
    } else {
        return 1.0;
    };
    alpha.trim().parse().expect("an alpha is a number")
}

fn version_on_screen_is_marked(page: &Page) {
    click(page, CHIP);
    let menu = page.get_by_test_id(VERSIONS);
    let rows = menu.get_by_test_id(VERSION);
    let shown = rows.having_text("v3");
    let other = rows.having_text("v1");
    let tick = "artifact-version-tick";
    expect(&menu.get_by_test_id(tick)).to_have_count(1);
    expect(&shown.get_by_test_id(tick)).to_have_count(1);
    expect(&shown).to_have_attribute("data-current", "true");
    expect(&shown.get_by_test_id("artifact-version-age")).to_be_visible();
    // Every row keeps the room for the tick, so the names begin on one line.
    let lefts = rows.evaluate_all(
        r"(rows) => new Set(rows.map((row) => {
          const label = [...row.querySelectorAll('span')].find((span) => /^v\d+$/.test(span.textContent ?? ''));
          return label ? Math.round(label.getBoundingClientRect().left) : Number.NaN;
        })).size",
    );
    assert_eq!(lefts, 1, "the names do not begin on one line");

    let shown_fill = background(&shown);
    assert_ne!(shown_fill, NO_COLOR);
    other.get_by_role(&Role::of("menuitem")).hover();
    // The color comes slowly.
    poll(|| background(&other)).until(|fill| fill != NO_COLOR);
    poll(|| alpha_of(&background(&other)) < alpha_of(&shown_fill)).to_be(true);
    page.press("Escape");
    expect(&menu).to_have_count(0);
}

fn delete_asks_first(page: &Page) {
    click(page, CHIP);
    pick_version(page, "v1");
    expect_text(page, CHIP, "v1");
    expect_gone(page, "artifact-delete-previous");

    click(page, CHIP);
    let rows = versions(page);
    let second = rows.having_text("v2");
    second.get_by_test_id(VERSION_DELETE).click();
    expect_words(page, CONFIRM, "Delete v2?");
    // The menu waits behind the question.
    expect_shown(page, VERSIONS);
    expect_inert(page, VERSIONS);
    let layers = page.evaluate(
        r#"() => {
          const layerOf = (element) => Number(getComputedStyle(element).zIndex);
          const dialog = document.querySelector('[data-testid="artifact-delete-confirm"]')?.closest('.fixed');
          return {
            menu: layerOf(document.querySelector('[data-testid="artifact-version-menu"]')),
            windows: layerOf(document.querySelector('[data-testid="window-overlay"]')),
            dialog: dialog ? layerOf(dialog) : null,
          };
        }"#,
    );
    let layer = |name: &str| layers[name].as_f64().unwrap_or(f64::NAN);
    assert!(layer("menu") > layer("windows"), "{layers}");
    assert!(layer("menu") < layer("dialog"), "{layers}");
    click(page, CONFIRM_NO);
    expect_gone(page, CONFIRM);
    expect_usable(page, VERSIONS);
    expect(&rows).to_have_count(3);

    second.get_by_test_id(VERSION_DELETE).click();
    click(page, CONFIRM_YES);
    expect_gone(page, CONFIRM);
    expect_shown(page, VERSIONS);
    expect(&rows).to_have_count(2);
    expect(&second).to_have_count(0);
    page.press("Escape");
    expect_gone(page, VERSIONS);
    expect_shown(page, WINDOW);
}

/// Sends an element the event `kind` with a file of this type, and with a text beside it as a copied cell of a spreadsheet has. Says
/// whether the app took the event.
#[track_caller]
fn carry(page: &Page, id: &str, kind: &str, media_type: &str, text: Option<&str>) -> Value {
    page.evaluate_with(
        r#"async ([id, kind, type, text]) => {
          const canvas = document.createElement('canvas');
          canvas.width = 120;
          canvas.height = 300;
          const blob = await new Promise((resolve) => canvas.toBlob(resolve, 'image/png'));
          const transfer = new DataTransfer();
          transfer.items.add(new File([blob], 'shot', { type }));
          if (text !== null) transfer.setData('text/plain', text);
          const init = { bubbles: true, cancelable: true };
          const event = kind === 'paste'
            ? new ClipboardEvent(kind, { ...init, clipboardData: transfer })
            : new DragEvent(kind, { ...init, dataTransfer: transfer });
          document.querySelector(`[data-testid="${id}"]`)?.dispatchEvent(event);
          return event.defaultPrevented;
        }"#,
        json!([id, kind, media_type, text]),
    )
}

/// Drops a picture on the message box.
#[track_caller]
fn drop_picture(page: &Page) {
    carry(page, "artifact-notes", "drop", "image/png", None);
}

/// How many messages went to the core.
#[track_caller]
fn send_count(page: &Page) -> usize {
    page.read("() => (window.__mockArtifactSends ?? []).length", ())
}

/// The notes of a message by its place, each with its number and its text.
#[track_caller]
fn sent_notes(page: &Page, place: usize) -> Value {
    page.evaluate_with(
        "(place) => window.__mockArtifactSends[place].input.notes.map((note) => [note.number, note.text])",
        place,
    )
}

fn images_in_a_message() {
    let page = open_task(&one(), &[]);
    click(&page, TOGGLE);
    page.get_by_test_id(CARD).first().click();
    let holder = page.get_by_test_id("artifact-notes");
    let field = page.get_by_test_id(FIELD);
    let notes = page.get_by_test_id(NOTE);

    field.fill("Like this");
    assert_eq!(carry(&page, FIELD, "paste", "image/png", None), true);
    expect(&notes).to_have_count(1);
    expect(&notes.nth(0)).to_contain_text("Image 1");
    expect(&field).to_have_value("Like this");
    notes.nth(0).get_by_test_id("artifact-note-image").hover();
    expect_shown(&page, "artifact-note-image-whole");

    // A copied cell has a picture beside its text. That is left to the browser, which pastes the text.
    assert_eq!(carry(&page, FIELD, "paste", "image/png", Some("A1")), false);
    expect(&notes).to_have_count(1);

    // Only a picture lights the box.
    carry(&page, "artifact-notes", "dragover", "text/plain", None);
    expect(&holder)
        .not()
        .to_have_some_attribute("data-image-over");
    carry(&page, "artifact-notes", "dragover", "image/png", None);
    expect_text(
        &page,
        "artifact-notes-drop-hint",
        "Drop to add it as a note",
    );
    drop_picture(&page);
    expect(&holder)
        .not()
        .to_have_some_attribute("data-image-over");
    expect(&notes).to_have_count(2);
    expect(&notes.nth(1)).to_contain_text("Image 2");

    list_scrolls_at_five(&page);

    // A picture beside the box, and a file in it that is no picture.
    carry(&page, VIEW, "drop", "image/png", None);
    carry(&page, "artifact-notes", "drop", "text/plain", None);
    expect(&notes).to_have_count(2);

    // A message that waits for the next agent keeps its pictures here, and one that an agent takes clears them.
    let answer = |answer: &Value| {
        page.evaluate_with(
            "(answer) => { window.__mockArtifactSendResult = answer; }",
            answer,
        );
    };
    answer(&json!({ "outcome": "held", "sessionId": null, "imagesNotSent": [1, 2] }));
    field.press("Enter");
    poll(|| send_count(&page)).to_be(1);
    // The message comes after the two pictures.
    assert_eq!(sent_notes(&page, 0), json!([[3, "Like this"]]));
    let images = page
        .evaluate("() => window.__mockArtifactSends[0].input.images.map((image) => image.number)");
    assert_eq!(images, json!([1, 2]));
    expect(&notes).to_have_count(2);
    answer(&json!({ "outcome": "sent", "sessionId": "session-1" }));
    field.press("Enter");
    expect(&notes).to_have_count(0);
}

/// Four notes fit. With a fifth the list scrolls, with the scroll bar of the app.
fn list_scrolls_at_five(page: &Page) {
    let notes = page.get_by_test_id(NOTE);
    let list = page.get_by_test_id("artifact-notes-list");
    let overflow = || list.evaluate("(element) => element.scrollHeight - element.clientHeight");
    drop_picture(page);
    drop_picture(page);
    expect(&notes).to_have_count(4);
    assert_eq!(overflow(), 0);
    drop_picture(page);
    expect(&notes).to_have_count(5);
    let over = overflow();
    assert!(
        over.as_f64().is_some_and(|over| over > 0.0),
        "nothing to scroll: {over}"
    );
    // `scrollbar-width` turns the app's own scroll bar off, and a white one of the system comes.
    let width = list.evaluate("(element) => getComputedStyle(element).scrollbarWidth");
    assert_eq!(width, "auto");
    for count in (2..=4).rev() {
        notes
            .nth(count)
            .get_by_role(&Role::of("button"))
            .last()
            .click();
        expect(&notes).to_have_count(count);
    }
}

/// The notes of an open canvas.
struct Notes<'a> {
    page: &'a Page,
    /// The message to the agent.
    field: Locator,
    rows: Locator,
    /// The field beside a mark that waits for its note.
    mark: Locator,
    picks: Cell<u32>,
}

impl Notes<'_> {
    /// Clicks on an element of a board, as the viewer tells it. Each element has a place of its own, because one inside the element of
    /// another mark joins that mark.
    #[track_caller]
    fn pick(&self, selector: &str) {
        let top = 10 + self.picks.get() * 40;
        self.picks.set(self.picks.get() + 1);
        set_picked(self.page, selector, top);
        self.push(&json!({
            "type": "pick", "board": 0, "boardTitle": "Pricing", "x": 20, "y": 20,
            "frameUrl": "about:blank",
        }));
        expect(&self.mark).to_be_focused();
    }

    /// Draws a line on the board.
    #[track_caller]
    fn stroke(&self) {
        self.push(&json!({
            "type": "stroke", "board": 0, "boardTitle": "Pricing",
            "points": [{ "x": 10, "y": 300 }, { "x": 110, "y": 340 }],
            "boardWidth": 1280, "boardHeight": 800,
        }));
    }

    #[track_caller]
    fn push(&self, event: &Value) {
        push(self.page, event);
    }

    /// How many marks wait for a note, as the canvas was last told.
    #[track_caller]
    fn pending(&self) -> usize {
        self.page.read(
            "() => window.__viewerStub.marks.filter((mark) => mark.pending).length",
            (),
        )
    }

    /// Writes a note at the mark and adds it.
    #[track_caller]
    fn add(&self, text: &str) {
        self.mark.fill(text);
        self.mark.press("Enter");
    }

    /// Sends a message.
    #[track_caller]
    fn send(&self, text: &str) {
        self.field.fill(text);
        self.field.press("Enter");
    }

    /// Escape at the mark drops it.
    #[track_caller]
    fn drop_mark(&self) {
        self.mark.press("Escape");
        expect(&self.mark).to_have_count(0);
    }
}

/// The element that the viewer finds under the next click.
#[track_caller]
fn set_picked(page: &Page, selector: &str, top: u32) {
    page.evaluate_with(
        "([selector, y]) => {
          window.__mockArtifactPick = { selector, text: selector, rect: { x: 10, y, width: 80, height: 20 } };
        }",
        json!([selector, top]),
    );
}

/// Closes the view and shows it again.
#[track_caller]
fn hide_and_show_view(page: &Page) {
    click(page, TOGGLE);
    expect_gone(page, VIEW);
    click(page, TOGGLE);
}

const WHOM: &str = "Send a message to the task's agent";

/// The parts follow each other on one canvas. Each leaves the notes as the next one needs them.
fn notes_and_marks() {
    set_timeout(45_000);
    let page = open_task(&one(), &[]);
    click(&page, TOGGLE);
    page.get_by_test_id(CARD).first().click();
    expect_text(&page, CHIP, "v3");
    let notes = Notes {
        page: &page,
        field: page.get_by_test_id(FIELD),
        rows: page.get_by_test_id(NOTE),
        mark: page.get_by_test_id("artifact-mark-note-input"),
        picks: Cell::new(0),
    };
    expect(&notes.field).to_have_attribute("placeholder", WHOM);
    stub_viewer(&page);

    add_notes(&notes);
    drop_marks(&notes);
    double_click_takes_back(&notes);
    rewrite_and_remove(&notes);
    tools(&notes);
    tool_drops_empty_mark(&notes);
    keys_and_play_drop_empty_mark(&notes);
    zoom_control(&notes);
    zoom_keys(&notes);
    save_while_typing(&notes);
    drafts_stay(&notes);
    send_all(&notes);
    send_by_keys(&notes);
    write_while_sending(&notes);
    failed_and_held_sends(&notes);

    // A menu over the view keeps the keys for itself.
    notes.field.fill("Not yet");
    click(&page, CHIP);
    let_go_of_keyboard(&page);
    page.press("Control+Enter");
    expect(&notes.field).to_have_value("Not yet");
    assert_eq!(send_count(&page), 6);
    page.press("Escape");

    // Marking all text of the app leaves the canvas out, which would stay tinted.
    let select = page
        .get_by_test_id(VIEWER)
        .evaluate("(element) => getComputedStyle(element).userSelect");
    assert_eq!(select, "none");
}

fn add_notes(notes: &Notes) {
    let Notes {
        page,
        field,
        rows,
        mark,
        ..
    } = notes;
    notes.pick("h1");
    // Nothing typed is no note.
    mark.press("Enter");
    expect(rows).to_have_count(0);
    mark.fill("Make the header blue");
    // A key that is held is one press, which began before the text of a next one could.
    page.key_down("Enter");
    expect(rows).to_have_count(1);
    page.key_down("Enter");
    page.key_up("Enter");
    expect(mark).to_have_count(0);
    expect(rows).to_have_count(1);
    notes.pick(".plan-3");
    notes.add("Drop the third plan");
    expect(rows).to_have_count(2);
    expect(&rows.nth(0)).to_contain_text("Make the header blue");
    expect(&rows.nth(1)).to_contain_text("Drop the third plan");
    // The canvas has the keyboard again after each note, so its keys for the zoom work.
    assert_eq!(viewer(page, "focuses"), 2);
    expect(field).to_have_attribute("placeholder", "Add a message");
}

fn drop_marks(notes: &Notes) {
    let Notes {
        page, rows, mark, ..
    } = notes;
    // Escape drops the mark alone.
    notes.pick("footer");
    mark.fill("Never mind");
    notes.drop_mark();
    expect(rows).to_have_count(2);
    expect_shown(page, WINDOW);
    assert_eq!(viewer(page, "focuses"), 3);

    // A click on nothing drops a mark with an empty field.
    notes.pick("aside");
    notes.push(&json!({ "type": "pickMissed" }));
    expect(mark).to_have_count(0);
    // So does one on the bare ground of a board, where no element is found.
    notes.pick("aside");
    page.evaluate("() => { window.__mockArtifactPick = null; }");
    notes.push(&json!({
        "type": "pick", "board": 0, "boardTitle": "Pricing", "x": 5, "y": 5,
        "frameUrl": "about:blank",
    }));
    expect(mark).to_have_count(0);
    // With a note begun it stays.
    notes.pick("aside");
    mark.fill("Keep me");
    notes.push(&json!({ "type": "pickMissed" }));
    expect(mark).to_have_value("Keep me");
    notes.drop_mark();
    expect(rows).to_have_count(2);
}

/// A double click takes back what its first click added, and nothing before it.
fn double_click_takes_back(notes: &Notes) {
    let Notes { page, mark, .. } = notes;
    let elements = || {
        page.evaluate(
            "() => window.__viewerStub.marks
              .filter((mark) => mark.pending).flatMap((mark) => mark.rects ?? []).length",
        )
    };
    let pick = |id: u32, y: u32| {
        notes.push(&json!({
            "type": "pick", "pickId": id, "board": 0, "boardTitle": "Pricing", "x": 20, "y": y,
            "frameUrl": "about:blank",
        }));
    };
    set_picked(page, "nav", 400);
    pick(7, 20);
    expect(mark).to_be_focused();
    set_picked(page, "main", 450);
    pick(8, 70);
    poll(elements).to_be(2);
    notes.push(&json!({ "type": "pickWithdrawn", "pickId": 8 }));
    poll(elements).to_be(1);
    expect(mark).to_have_count(1);
    notes.drop_mark();
}

fn rewrite_and_remove(notes: &Notes) {
    let Notes {
        page, rows, mark, ..
    } = notes;
    // A click on a mark opens its note.
    notes.push(&json!({ "type": "mark", "number": 2 }));
    expect(mark).to_have_value("Drop the third plan");
    notes.add("Drop the fourth plan");
    expect(&rows.nth(1)).to_contain_text("Drop the fourth plan");
    // A click on its row moves the canvas to the mark.
    rows.nth(1).get_by_test_id("artifact-note-glide").click();
    poll(|| page.evaluate("() => window.__viewerStub.glides.length")).to_be(1);

    rows.nth(0).get_by_test_id("artifact-note-remove").click();
    expect(rows).to_have_count(1);
    expect(&rows.nth(0)).to_contain_text("Drop the fourth plan");
}

/// The tool that the canvas was last told.
#[track_caller]
fn sent_tool(page: &Page) -> Value {
    page.evaluate("() => window.__viewerStub.tools.at(-1)")
}

/// Presses a key with the view itself in focus.
#[track_caller]
fn press_in_view(page: &Page, keys: &str) {
    page.get_by_test_id(VIEW).press(keys);
}

fn tools(notes: &Notes) {
    let Notes { page, field, .. } = notes;
    expect_pressed(page, DRAW, true);
    expect_pressed(page, SELECT, false);
    poll(|| sent_tool(page)).to_be("draw");
    // After its name only the key of a button is read out.
    expect(&page.get_by_test_id(DRAW)).to_have_accessible_description("1");
    expect(&page.get_by_test_id(SELECT)).to_have_accessible_description("2");
    // Select also draws a box, so there is no third tool.
    expect_gone(page, "artifact-tool-box");

    click(page, DRAW);
    expect_pressed(page, DRAW, false);
    poll(|| sent_tool(page)).to_be("none");
    click(page, SELECT);
    expect_pressed(page, SELECT, true);
    poll(|| sent_tool(page)).to_be("select");
    press_in_view(page, "2");
    expect_pressed(page, SELECT, false);
    press_in_view(page, "2");
    expect_pressed(page, SELECT, true);
    press_in_view(page, "1");
    expect_pressed(page, DRAW, true);
    // While the canvas has the keyboard, it passes the key on.
    notes.push(&json!({ "type": "tool", "tool": "select" }));
    expect_pressed(page, SELECT, true);
    // In a field a digit is a text.
    field.press("1");
    expect(field).to_have_value("1");
    expect_pressed(page, SELECT, true);
    field.fill("");
    field.blur();
    press_in_view(page, "1");
    poll(|| sent_tool(page)).to_be("draw");
}

/// A tool that goes off or changes takes a mark with an empty field along.
fn tool_drops_empty_mark(notes: &Notes) {
    let Notes {
        page, rows, mark, ..
    } = notes;
    notes.stroke();
    expect(mark).to_be_focused();
    click(page, SELECT);
    expect_pressed(page, SELECT, true);
    expect(mark).to_have_count(0);
    poll(|| notes.pending()).to_be(0);

    notes.pick("nav");
    click(page, SELECT);
    expect_pressed(page, SELECT, false);
    expect(mark).to_have_count(0);
    poll(|| notes.pending()).to_be(0);

    // One with a note begun stays.
    click(page, SELECT);
    notes.pick("header");
    mark.fill("Keep me");
    click(page, DRAW);
    expect_pressed(page, DRAW, true);
    expect(mark).to_have_value("Keep me");
    notes.drop_mark();
    expect(rows).to_have_count(1);
}

fn keys_and_play_drop_empty_mark(notes: &Notes) {
    let Notes { page, mark, .. } = notes;
    expect_pressed(page, DRAW, true);
    // The key of the other tool, pressed outside of the field.
    notes.stroke();
    expect(mark).to_be_focused();
    mark.blur();
    press_in_view(page, "2");
    expect_pressed(page, SELECT, true);
    expect(mark).to_have_count(0);
    poll(|| notes.pending()).to_be(0);
    press_in_view(page, "1");
    expect_pressed(page, DRAW, true);

    // Play gives the page on the board the mouse, so the tool goes off.
    notes.stroke();
    expect(mark).to_be_focused();
    notes.push(&json!({ "type": "live", "board": 0 }));
    expect_pressed(page, DRAW, false);
    expect(mark).to_have_count(0);
    poll(|| notes.pending()).to_be(0);
    notes.push(&json!({ "type": "live", "board": null }));
    click(page, DRAW);
    expect_pressed(page, DRAW, true);
}

fn zoom_control(notes: &Notes) {
    let page = notes.page;
    // The control stays where it is, whatever number it shows.
    let place = || {
        let area = page.get_by_test_id("artifact-zoom").try_bounding_box();
        area.map(|area| (area.x, area.width))
    };
    let moves = |event: Value| notes.push(&event);
    // There is no number until the canvas says where it opened.
    expect_text(page, ZOOM, "");
    let at_first = place();
    moves(json!({ "type": "view", "x": 0, "y": 0, "zoom": 1 }));
    expect_text(page, ZOOM, "100%");
    assert_eq!(place(), at_first);
    moves(json!({ "type": "view", "x": 0, "y": 0, "zoom": 1.4 }));
    expect_text(page, ZOOM, "140%");
    assert_eq!(place(), at_first);
    click(page, "artifact-zoom-percent");
    expect_text(page, ZOOM, "100%");

    click(page, FIT_VIEW);
    expect_text(page, ZOOM, "80%");
    expect_pressed(page, FIT_VIEW, true);
    assert_eq!(place(), at_first);
    // A drag puts the fit out.
    moves(json!({ "type": "view", "x": 0, "y": 40, "zoom": 0.8 }));
    expect_pressed(page, FIT_VIEW, false);
    moves(json!({ "type": "view", "x": 0, "y": 0, "zoom": 0.8, "fit": "view" }));
    expect_pressed(page, FIT_VIEW, true);
    // Only one of the two is lit.
    click(page, FIT_WIDTH);
    expect_text(page, ZOOM, "90%");
    expect_pressed(page, FIT_WIDTH, true);
    expect_pressed(page, FIT_VIEW, false);
    assert_eq!(place(), at_first);
    // A second click puts it out.
    click(page, FIT_VIEW);
    expect_pressed(page, FIT_VIEW, true);
    click(page, FIT_VIEW);
    expect_text(page, ZOOM, "100%");
    expect_pressed(page, FIT_VIEW, false);
    assert_eq!(
        zoom_presses(page),
        json!({ "resets": 2, "widthFits": 1, "fits": 2 })
    );
}

fn zoom_keys(notes: &Notes) {
    let Notes { page, field, .. } = notes;
    expect(&page.get_by_test_id("artifact-zoom-percent"))
        .to_have_accessible_description("Reset zoom to 100% (3)");
    // The tips of the fits repeat their names, so only the key is read out.
    expect(&page.get_by_test_id(FIT_WIDTH)).to_have_accessible_description("4");
    expect(&page.get_by_test_id(FIT_VIEW)).to_have_accessible_description("5");

    press_in_view(page, "4");
    expect_pressed(page, FIT_WIDTH, true);
    press_in_view(page, "5");
    expect_pressed(page, FIT_VIEW, true);
    press_in_view(page, "3");
    expect_text(page, ZOOM, "100%");
    expect_pressed(page, FIT_VIEW, false);

    press_in_view(page, "4");
    expect_pressed(page, FIT_WIDTH, true);
    press_in_view(page, "ControlOrMeta+0");
    expect_text(page, ZOOM, "100%");
    expect_pressed(page, FIT_WIDTH, false);

    // A key in the page of the canvas comes as an event. It puts a fit out too.
    let by_width = json!({ "type": "zoomKey", "zoom": "width" });
    notes.push(&by_width);
    expect_pressed(page, FIT_WIDTH, true);
    notes.push(&by_width);
    expect_text(page, ZOOM, "100%");
    expect_pressed(page, FIT_WIDTH, false);

    // In a field a digit is a text.
    let before = zoom_presses(page);
    field.press("5");
    expect(field).to_have_value("5");
    assert_eq!(zoom_presses(page), before);
    field.fill("");
    field.blur();

    // A key that is held acts once.
    page.get_by_test_id(VIEW).focus();
    page.key_down("5");
    page.key_down("5");
    page.key_up("5");
    expect_pressed(page, FIT_VIEW, true);
    let mut wanted = before.clone();
    wanted["fits"] = json!(before["fits"].as_u64().unwrap_or_default() + 1);
    assert_eq!(zoom_presses(page), wanted);
    press_in_view(page, "3");
    expect_text(page, ZOOM, "100%");
}

/// An agent's save loads the page of the canvas again. For a moment it has no marks, until the view sends them once more.
#[track_caller]
fn save_lands(notes: &Notes) {
    let page = notes.page;
    page.evaluate(
        "() => {
          window.__viewerStub.marks = [];
          window.__pushViewerEvent({ type: 'view', x: 0, y: 0, zoom: 1 });
        }",
    );
    poll(|| page.evaluate("() => window.__viewerStub.marks.length")).to_be(0);
    notes.push(&json!({ "type": "loaded", "version": 3, "kind": "canvas", "boards": 1 }));
    poll(|| page.evaluate("() => window.__viewerStub.marks.some((mark) => mark.pending)"))
        .to_be(true);
}

/// A save that comes while somebody types takes no key.
fn save_while_typing(notes: &Notes) {
    let Notes {
        page,
        field,
        rows,
        mark,
        ..
    } = notes;
    notes.stroke();
    expect(mark).to_be_focused();
    page.type_text("Wider");
    // It has to be the same field afterwards, and not a new one with the same text.
    mark.evaluate("(element) => { element.dataset.probe = 'kept'; }");
    save_lands(notes);
    page.type_text(" gap");
    expect(mark).to_have_value("Wider gap");
    expect(mark).to_be_focused();
    expect(mark).to_have_attribute("data-probe", "kept");

    // The field of the mark comes back, and leaves the keyboard with the message.
    field.click();
    page.type_text("Overall");
    save_lands(notes);
    page.type_text(" too");
    expect(field).to_have_value("Overall too");
    expect(field).to_be_focused();
    expect(mark).to_have_value("Wider gap");
    field.fill("");
    notes.drop_mark();
    expect(rows).to_have_count(1);
}

/// What somebody wrote and did not send stays, wherever they go.
fn drafts_stay(notes: &Notes) {
    let Notes {
        page,
        field,
        rows,
        mark,
        ..
    } = notes;
    click(page, BACK);
    expect_shown(page, OVERVIEW);
    page.get_by_test_id(CARD).first().click();
    expect(rows).to_have_count(1);

    // Escape clears the message and nothing else.
    field.fill("Never mind");
    field.press("Escape");
    expect(field).to_have_value("");
    expect(field).to_be_focused();
    expect(rows).to_have_count(1);
    expect_shown(page, VIEW);
    expect_shown(page, WINDOW);

    field.fill("Half a thought");
    hide_and_show_view(page);
    expect(field).to_have_value("Half a thought");
    stub_viewer(page);

    // A note that was begun.
    notes.pick("h3");
    mark.fill("Half a note");
    hide_and_show_view(page);
    stub_viewer(page);
    expect(mark).to_have_value("Half a note");
    notes.drop_mark();
    expect(rows).to_have_count(1);

    // A note that is written anew.
    notes.push(&json!({ "type": "mark", "number": 1 }));
    expect(mark).to_have_value("Drop the fourth plan");
    mark.fill("Drop the fifth plan");
    hide_and_show_view(page);
    stub_viewer(page);
    expect(mark).to_have_value("Drop the fifth plan");
    mark.press("Enter");
    expect(&rows.nth(0)).to_contain_text("Drop the fifth plan");
    expect(mark).to_have_count(0);
}

fn send_all(notes: &Notes) {
    let Notes {
        page, field, rows, ..
    } = notes;
    notes.send("Say the total on the button");
    expect(rows).to_have_count(0);
    expect(field).to_have_value("");
    let sends: Vec<Value> = page.read("() => window.__mockArtifactSends ?? []", ());
    assert_eq!(sends.len(), 1);
    let send = &sends[0];
    assert_eq!(send["taskId"], TASK);
    assert_eq!(send["input"]["kind"], "notes");
    assert_eq!(send["input"]["artifactId"], "art-pricing");
    assert_eq!(send["input"]["version"], 3);
    assert_eq!(
        sent_notes(page, 0),
        json!([
            [1, "Drop the fifth plan"],
            [2, "Say the total on the button"]
        ])
    );
    // The canvas moved so that its picture has every mark, and went back.
    poll(|| viewer(page, "picture")).to_be(json!(["showMarks", "returnFromMarks"]));
}

fn send_by_keys(notes: &Notes) {
    let Notes { page, rows, .. } = notes;
    stub_viewer(page);
    // With no field in focus.
    notes.pick("h2");
    notes.add("A note sent from the window");
    expect(rows).to_have_count(1);
    let_go_of_keyboard(page);
    page.press("Control+Enter");
    poll(|| send_count(page)).to_be(2);
    expect(rows).to_have_count(0);

    // With the canvas in focus, which passes the keys on.
    notes.pick("h3");
    notes.add("A note sent from the canvas");
    expect(rows).to_have_count(1);
    notes.push(&json!({ "type": "send" }));
    poll(|| send_count(page)).to_be(3);
    expect(rows).to_have_count(0);
}

/// The fields are free at once, so that the next message can be written and sent while the first is on its way.
fn write_while_sending(notes: &Notes) {
    let Notes {
        page,
        field,
        rows,
        mark,
        ..
    } = notes;
    page.evaluate(
        "() => {
          window.__mockArtifactSendGate = new Promise((resolve) => { window.__openArtifactSendGate = resolve; });
        }",
    );
    notes.pick(".plan-1");
    mark.fill("Held while the agent starts");
    mark.press("Control+Enter");
    expect(mark).to_have_count(0);
    expect(rows).to_have_count(0);
    expect(field).to_have_attribute("placeholder", "Sending");
    expect_shown(page, SENDING);

    notes.pick(".plan-2");
    notes.add("Written meanwhile");
    expect(rows).to_have_count(1);
    notes.send("And a message");
    expect(rows).to_have_count(0);
    expect(field).to_have_value("");
    poll(|| send_count(page)).to_be(5);

    field.fill("Still typing");
    page.evaluate(
        "() => {
          window.__openArtifactSendGate();
          window.__mockArtifactSendGate = null;
        }",
    );
    field.fill("");
    expect(field).to_have_attribute("placeholder", WHOM);
    expect(rows).to_have_count(0);
    let texts = page.evaluate(
        "() => window.__mockArtifactSends.slice(3).map((send) => send.input.notes.map((note) => note.text))",
    );
    assert_eq!(
        texts,
        json!([
            ["Held while the agent starts"],
            ["Written meanwhile", "And a message"],
        ])
    );
}

fn failed_and_held_sends(notes: &Notes) {
    let Notes { page, rows, .. } = notes;
    // One that fails brings its notes back.
    page.evaluate(
        "() => {
          const gate = Promise.reject(new Error('The agent could not start.'));
          gate.catch(() => undefined);
          window.__mockArtifactSendGate = gate;
        }",
    );
    notes.send("Try this");
    expect(rows).to_have_count(1);
    expect(&rows.nth(0)).to_contain_text("Try this");
    expect(&page.get_by_text("Couldn't send the notes")).to_be_visible();
    page.evaluate("() => { window.__mockArtifactSendGate = null; }");
    rows.nth(0).get_by_test_id("artifact-note-remove").click();
    expect(rows).to_have_count(0);

    // One that waits for an agent says so.
    page.evaluate(
        "() => {
          const { localArtifacts } = window.electronAPI;
          window.__realSend = localArtifacts.send;
          localArtifacts.send = async () => ({ outcome: 'held', sessionId: null });
        }",
    );
    notes.send("For later");
    expect(&page.get_by_text("Held for the next agent").last()).to_be_visible();
    expect(rows).to_have_count(0);
    page.evaluate("() => { window.electronAPI.localArtifacts.send = window.__realSend; }");
}

fn overview_cards() {
    set_timeout(30_000);
    let page = open_task(&one(), &[STILL]);
    click(&page, TOGGLE);
    let cards = page.get_by_test_id(CARD);
    expect(&cards).to_have_count(1);
    let card = cards.first();
    expect(&card.get_by_test_id(CARD_STILL)).to_be_visible();
    let version = card.get_by_test_id("artifact-card-kind");
    expect(&version).to_have_text("v3");
    // It has a tint, so that nobody reads it as a part of the name.
    assert_ne!(background(&version), NO_COLOR);
    expect(&card.get_by_test_id(CARD_AGE)).to_contain_text("Updated");

    // New canvas is the first tile, so that no long list pushes it out of sight.
    let tiles = page.locator(
        r#"[data-testid="artifacts-view-new-canvas"], [data-testid="artifacts-view-card"]"#,
    );
    expect(&tiles.first()).to_have_attribute("data-testid", NEW_CANVAS);
    click(&page, NEW_CANVAS);
    expect_words(&page, "artifact-pill", "Untitled canvas");
    expect_text(&page, CHIP, "v1");
    click(&page, BACK);
    expect(&cards).to_have_count(2);

    // Of two texts only the link brings something.
    paste_text(&page, "just some words");
    paste_text(&page, "https://example.com/pricing");
    expect_words(&page, "artifact-pill", "example.com");
    click(&page, BACK);
    expect(&cards).to_have_count(3);
}

/// As many copies of the canvas, each with a name of its own.
fn many(count: usize, name: impl Fn(usize) -> String) -> Value {
    let artifacts: Vec<Value> = (0..count)
        .map(|place| {
            let mut artifact = pricing();
            artifact["id"] = json!(format!("art-{place}"));
            artifact["name"] = json!(name(place));
            artifact
        })
        .collect();
    of_task(&artifacts)
}

fn new_canvas_in_reach() {
    set_timeout(45_000);
    let page = open_task(
        &many(60, |place| {
            let long = "with a name that goes on and on ".repeat(6);
            format!("Sample {place} {long}")
        }),
        &[],
    );
    click(&page, TOGGLE);
    expect_count(&page, CARD, 60);
    let new_canvas = page.get_by_test_id(NEW_CANVAS);
    expect(&new_canvas).to_be_in_viewport_by(0.99);
    // The list is longer than the view.
    expect(&page.get_by_test_id(CARD).last())
        .not()
        .to_be_in_viewport();
    new_canvas.click();
    expect_words(&page, "artifact-pill", "Untitled canvas");
}

const OVERVIEW_CANVAS: &str = "artifacts-overview-canvas";

/// The zoom of the overview.
#[track_caller]
fn overview_zoom(page: &Page) -> f64 {
    let zoom = page
        .get_by_test_id(OVERVIEW_CANVAS)
        .get_attribute("data-zoom");
    zoom.and_then(|zoom| zoom.parse().ok()).unwrap_or_default()
}

/// Whether all of a card is inside the overview, but for a pixel.
#[track_caller]
fn is_whole(page: &Page, card: &Locator) -> bool {
    let view = page.get_by_test_id(OVERVIEW_CANVAS).bounding_box();
    let card = card.bounding_box();
    card.x >= view.x - 1.0
        && card.y >= view.y - 1.0
        && card.right() <= view.right() + 1.0
        && card.bottom() <= view.bottom() + 1.0
}

/// The parts follow each other on one overview.
fn overview_is_a_canvas() {
    set_timeout(45_000);
    let page = open_task(&many(10, |place| format!("Sample {place}")), &[]);
    click(&page, TOGGLE);
    let canvas = page.get_by_test_id(OVERVIEW_CANVAS);
    let cards = page.get_by_test_id(CARD);
    expect(&cards).to_have_count(10);
    // It is measured once the view has come to its place.
    expect_view_stands(&page);

    // It opens so that every card is whole.
    expect(&canvas).to_have_attribute("data-fitted", "true");
    let fitted = overview_zoom(&page);
    assert!(fitted >= 0.75, "too small: {fitted}");
    assert!(fitted < 1.0, "nothing had to be fitted: {fitted}");
    assert!(
        is_whole(&page, &page.get_by_test_id(NEW_CANVAS)),
        "New canvas is cut off"
    );
    assert!(is_whole(&page, &cards.last()), "the last card is cut off");
    expect_pressed(&page, FIT_VIEW, true);
    // The cards fill the width by themselves, so there is no fit for it.
    expect_gone(&page, FIT_WIDTH);
    expect_text(&page, ZOOM, format!("{:.0}%", (fitted * 100.0).round()));

    // With all in sight the wheel moves nothing.
    let before = cards.first().bounding_box();
    let (x, y) = before.middle();
    page.mouse_move(x, y);
    page.mouse_wheel(0.0, 300.0);
    settle_frames(&page, 2);
    let after = cards.first().bounding_box();
    assert!(
        (after.y - before.y).abs() < 0.5,
        "the wheel moved a card: {before:?}, {after:?}"
    );
    expect(&canvas).to_have_attribute("data-fitted", "true");

    wheel_and_drag(&page, fitted);
    keyboard_brings_into_view(&page);
    fit_brings_all_back(&page, fitted);
    overview_zoom_keys(&page);

    click(&page, FIT_VIEW);
    cards.nth(5).click();
    expect_words(&page, "artifact-pill", "Sample 5");
}

fn wheel_and_drag(page: &Page, fitted: f64) {
    let canvas = page.get_by_test_id(OVERVIEW_CANVAS);
    let card = page.get_by_test_id(CARD).nth(8);
    // With Control the wheel zooms.
    let (x, y) = card.bounding_box().middle();
    page.mouse_move(x, y);
    page.key_down("Control");
    page.mouse_wheel(0.0, -500.0);
    page.key_up("Control");
    poll(|| overview_zoom(page)).until(|zoom| *zoom > fitted * 1.5);
    expect(&canvas).to_have_attribute("data-fitted", "false");
    expect_pressed(page, FIT_VIEW, false);

    // A drag that begins on a card moves the overview, and does not open the card.
    let before = card.bounding_box();
    let (x, y) = before.middle();
    page.mouse_move(x, y);
    page.mouse_down();
    page.mouse_move_in(x + 60.0, y + 40.0, 6);
    page.mouse_up();
    let after = card.bounding_box();
    assert!(after.x - before.x > 40.0, "{before:?}, {after:?}");
    assert!(after.y - before.y > 20.0, "{before:?}, {after:?}");
    expect_gone(page, "artifact-pill");
    expect(&canvas).to_be_visible();

    // The wheel stops at the first row.
    let view = canvas.bounding_box();
    let (x, y) = view.middle();
    page.mouse_move(x, y);
    let top = || (page.get_by_test_id(NEW_CANVAS).bounding_box().y - view.y).round();
    page.mouse_wheel(0.0, 5000.0);
    poll(top).until(|top| *top < 0.0);
    page.mouse_wheel(0.0, -5000.0);
    poll(top).to_be(12.0);
}

fn keyboard_brings_into_view(page: &Page) {
    let canvas = page.get_by_test_id(OVERVIEW_CANVAS);
    let last = page.get_by_test_id(CARD).last();
    assert!(!is_whole(page, &last), "the last card is in view already");
    // After a key the focus counts as one of the keyboard.
    page.press("Shift");
    last.focus();
    let view = canvas.bounding_box();
    poll(|| last.bounding_box().y).until(|top| *top < view.bottom());
    // A scroll of the browser would leave the cards out of their places.
    let scrolled = canvas.evaluate("(element) => [element.scrollTop, element.scrollLeft]");
    assert_eq!(scrolled, json!([0, 0]));
}

fn fit_brings_all_back(page: &Page, fitted: f64) {
    let canvas = page.get_by_test_id(OVERVIEW_CANVAS);
    let last = page.get_by_test_id(CARD).last();
    // Each card glides there from where it was. What moves is its cell, which can hold more than the card.
    let before = last.bounding_box();
    let started = page.evaluate(
        r#"() => {
          document.querySelector('[data-testid="artifact-fit-view"]').click();
          const all = [...document.querySelectorAll('[data-testid="artifacts-view-card"]')];
          const { x, y } = all.at(-1).getBoundingClientRect();
          const layer = document.querySelector('[data-testid="artifacts-overview-canvas"]')?.firstElementChild;
          const cellOf = (card) => {
            let node = card;
            while (node.parentElement && node.parentElement !== layer) node = node.parentElement;
            return node;
          };
          const glides = (card) => cellOf(card).getAnimations().some((one) => !(one instanceof CSSTransition));
          return { gliding: all.filter(glides).length, x, y };
        }"#,
    );
    let is_near = |name: &str, from: f64| {
        started[name]
            .as_f64()
            .is_some_and(|start| (start - from).abs() < 2.0)
    };
    assert_eq!(started["gliding"], 10);
    assert!(is_near("x", before.x), "{started}, {before:?}");
    assert!(is_near("y", before.y), "{started}, {before:?}");
    expect(&canvas).to_have_attribute("data-fitted", "true");
    let zoom = overview_zoom(page);
    assert!((zoom - fitted).abs() < 0.005, "{zoom} and not {fitted}");
    poll(|| is_whole(page, &last)).to_be(true);

    let_go_of_keyboard(page);
    page.press("Control+0");
    expect_text(page, ZOOM, "100%");
    expect(&canvas).to_have_attribute("data-fitted", "false");
    page.press("Control+=");
    expect_text(page, ZOOM, "120%");
}

fn overview_zoom_keys(page: &Page) {
    let canvas = page.get_by_test_id(OVERVIEW_CANVAS);
    page.press("5");
    expect(&canvas).to_have_attribute("data-fitted", "true");
    page.press("5");
    expect(&canvas).to_have_attribute("data-fitted", "false");
    expect_text(page, ZOOM, "100%");
    page.press("Control+=");
    expect_text(page, ZOOM, "120%");
    page.press("3");
    expect_text(page, ZOOM, "100%");
    // A key that is held acts once. It repeats once here, because a second time would turn the fit on again.
    page.key_down("5");
    expect(&canvas).to_have_attribute("data-fitted", "true");
    page.key_down("5");
    page.key_up("5");
    // Read once, because the canvas writes this while it handles the key.
    assert_eq!(canvas.get_attribute("data-fitted").as_deref(), Some("true"));
    page.press("5");
    expect(&canvas).to_have_attribute("data-fitted", "false");
    expect_text(page, ZOOM, "100%");
}

const DESIGNER: &str = "sess-design";
/// The mark on the Artifacts button.
const BADGE: &str = "artifacts-designer-state";
const AGENT_BAR: &str = "artifact-agent-drawer-handle";
/// The terminal below the bar.
const AGENT_BODY: &str = "artifact-agent-drawer-body";
const AGENT_PANE: &str = "artifact-agent-terminal-pane";
const TURN_TIME: &str = "artifact-agent-drawer-turn-time";
const BUTTON_WAITING: &str = "Toggle artifacts, Designer waiting";
const BUTTON_WORKING: &str = "Toggle artifacts, Designer working";

/// Changes a session in the page. A null takes the value away.
#[track_caller]
fn patch_session(page: &Page, session: &str, patch: &Value) {
    page.evaluate_with(
        "([id, patch]) => {
          const fields = Object.fromEntries(Object.entries(patch).map(([name, value]) => [name, value ?? undefined]));
          window.__zustandStores.session.setState((state) => ({
            sessions: state.sessions.map((session) => (session.id === id ? { ...session, ...fields } : session)),
          }));
        }",
        json!([session, patch]),
    );
}

#[track_caller]
fn patch_designer(page: &Page, patch: &Value) {
    patch_session(page, DESIGNER, patch);
}

#[track_caller]
fn expect_badge(page: &Page, state: &str) {
    expect_attribute(page, BADGE, "data-badge", state);
}

/// What the Design agent runs on, one pill for each.
fn runs_on(page: &Page) -> Locator {
    page.get_by_test_id("artifact-agent-drawer-runs-on")
        .locator("span")
}

/// The parts follow each other in one window. Each leaves the agent as the next one needs it.
fn agent_bar_and_badge() {
    set_timeout(60_000);
    let page = open_task(&one(), &[include_str!("seeds/artifacts_view_designer.js")]);
    badge_with_view_closed(&page);
    badge_on_the_form(&page);

    click(&page, TOGGLE);
    page.get_by_test_id(CARD).first().click();
    bar_only_when_needed(&page);

    // Once somebody wrote to it, the bar names the agent. Its state is on the button alone.
    patch_designer(&page, &json!({ "hasUserInput": true }));
    set_activity(&page, DESIGNER, "thinking");
    expect_words(&page, AGENT_BAR, "Designer");
    expect_attribute(&page, AGENT_BAR, "aria-expanded", "false");
    expect_badge(&page, "running");
    expect(&page.get_by_test_id(AGENT_BAR).locator("[data-mark]")).to_have_count(0);
    expect_gone(&page, AGENT_BODY);

    // First what it was started with, and then what it says itself.
    expect(&runs_on(&page)).to_have_texts(&["Claude", "haiku", "low", "Bypass"]);
    page.evaluate(
        "() => {
          const model = { id: 'claude-haiku-5-5', displayName: 'Haiku 5.5', effort: 'medium', reportedByAgent: true };
          window.__zustandStores.session.setState((state) => ({
            sessionUsage: { ...state.sessionUsage, 'sess-design': { model } },
          }));
        }",
    );
    expect(&runs_on(&page)).to_have_texts(&["Claude", "Haiku 5.5", "medium", "Bypass"]);

    time_of_a_turn(&page);
    time_in_a_narrow_bar(&page);
    works_from_the_first_message(&page);
    message_to_the_other_agent(&page);
    drawer_and_its_height(&page);
    timeline_above_the_terminal(&page);
    task_agent_takes_the_bar(&page);
    no_agent_left(&page);
}

fn badge_with_view_closed(page: &Page) {
    let toggle = page.get_by_test_id(TOGGLE);
    // Nobody has written to it yet.
    expect_badge(page, "attention");
    expect(&toggle).to_have_accessible_name(BUTTON_WAITING);
    // The tip tells what the button does and its keys, with a Design agent and without one.
    expect(&toggle).to_have_accessible_description(pattern("^Show artifacts", ""));
    let tip = toggle.get_attribute("aria-description").unwrap_or_default();
    set_activity(page, DESIGNER, "thinking");
    expect_badge(page, "running");
    expect(&toggle).to_have_accessible_name(BUTTON_WORKING);
    expect(&toggle).to_have_accessible_description(&tip);
    // Something moves only while something works.
    let animations = || {
        page.get_by_test_id(BADGE)
            .evaluate("(element) => element.getAnimations({ subtree: true }).length")
    };
    poll(animations).to_be(1);
    set_activity(page, DESIGNER, "idle");
    expect_badge(page, "attention");
    poll(animations).to_be(0);
    patch_designer(page, &json!({ "status": "exited" }));
    expect_gone(page, BADGE);
    expect(&toggle).to_have_accessible_name("Toggle artifacts");
    expect(&toggle).to_have_accessible_description(&tip);
    patch_designer(page, &json!({ "status": "running" }));
    expect_badge(page, "attention");
}

/// The form has a bar with a button of its own.
fn badge_on_the_form(page: &Page) {
    let window = page.get_by_test_id(WINDOW);
    window
        .get_by_role(&Role::exactly("button", "Actions"))
        .click();
    page.get_by_role(&Role::of("menu"))
        .get_by_role(&Role::named("button", "Edit"))
        .click();
    // Only the bar of the form has this line.
    let bar = page
        .get_by_test_id(TITLE_BAR)
        .having(&page.get_by_test_id("edit-titlebar-divider"));
    let toggle = bar.get_by_test_id(TOGGLE);
    let badge = bar.get_by_test_id(BADGE);
    expect(&badge).to_have_attribute("data-badge", "attention");
    expect(&toggle).to_have_accessible_name(BUTTON_WAITING);
    set_activity(page, DESIGNER, "thinking");
    expect(&badge).to_have_attribute("data-badge", "running");
    expect(&toggle).to_have_accessible_name(BUTTON_WORKING);
    set_activity(page, DESIGNER, "idle");
    expect(&badge).to_have_attribute("data-badge", "attention");
    window.get_by_role(&Role::named("button", "Cancel")).click();
    expect(&bar).to_have_count(0);
    expect_badge(page, "attention");
}

/// An agent that nobody wrote to has no bar, unless it waits for somebody.
fn bar_only_when_needed(page: &Page) {
    set_designer(page, &designer());
    expect_attribute(page, FIELD, "placeholder", "Send a message to the Designer");
    expect_gone(page, AGENT_BAR);
    expect_badge(page, "attention");
    // It was asked for as the canvas opened, before any message, and again once the task has its work tree.
    let asked_for = || page.evaluate("() => window.__mockArtifactWarms");
    poll(asked_for).to_be(json!([TASK]));
    page.evaluate_with(
        "(id) => {
          window.__zustandStores.board.setState((state) => ({
            tasks: state.tasks.map((task) => (task.id === id ? { ...task, worktree_path: '/mock/worktrees/1' } : task)),
          }));
        }",
        TASK,
    );
    poll(asked_for).to_be(json!([TASK, TASK]));
    set_activity(page, DESIGNER, "permission");
    expect_shown(page, AGENT_BAR);
    expect_badge(page, "attention");
    set_activity(page, DESIGNER, "idle");
    expect_gone(page, AGENT_BAR);
    patch_designer(page, &json!({ "startStalled": true }));
    expect_shown(page, AGENT_BAR);
    patch_designer(page, &json!({ "startStalled": false }));
    expect_gone(page, AGENT_BAR);
}

/// The date of the page this many seconds ago.
#[track_caller]
fn seconds_ago(page: &Page, seconds: u32) -> Value {
    page.evaluate_with(
        "(seconds) => new Date(Date.now() - seconds * 1000).toISOString()",
        seconds,
    )
}

/// Nothing before the first turn, a count while one runs, and then how long it was.
fn time_of_a_turn(page: &Page) {
    let time = page.get_by_test_id(TURN_TIME);
    expect(&time).to_have_count(0);
    // The count goes on while this looks at it.
    patch_designer(
        page,
        &json!({ "designAgentTurnStartedAt": seconds_ago(page, 125) }),
    );
    expect(&time).to_have_text(pattern(r"^2m \d+s$", ""));
    expect(&time).to_have_accessible_description("This turn");
    let first = time.text_content();
    expect(&time).not().to_have_text(first);

    let ended = json!({ "designAgentTurnStartedAt": null, "designAgentLastTurnMs": 760_000 });
    patch_designer(page, &ended);
    expect(&time).to_have_text("12m 40s");
    expect(&time).to_have_accessible_description("Last turn");

    let began = seconds_ago(page, 0);
    patch_designer(
        page,
        &json!({ "designAgentTurnStartedAt": began, "designAgentLastTurnMs": null }),
    );
    expect(&time).to_have_text(pattern(r"^\d+s$", ""));
    expect(&time).to_have_accessible_description("This turn");
    patch_designer(page, &ended);
}

/// Where the pills and the time are in the bar.
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct BarParts {
    pills_width: f64,
    gap: f64,
    time_width: f64,
    room_after: f64,
}

/// The time stands right after the pills. In a narrow bar they give way, and it stays whole.
fn time_in_a_narrow_bar(page: &Page) {
    let bar = page.get_by_test_id(AGENT_BAR);
    let measure = || -> BarParts {
        let parts = bar.evaluate(
            r#"(element) => {
              const box = (id) => {
                const found = element.querySelector(`[data-testid="${id}"]`);
                if (!found) throw new Error(`no ${id}`);
                return found.getBoundingClientRect();
              };
              const pills = box('artifact-agent-drawer-runs-on');
              const time = box('artifact-agent-drawer-turn-time');
              return {
                pillsWidth: pills.width, gap: time.left - pills.right, timeWidth: time.width,
                roomAfter: element.getBoundingClientRect().right - time.right,
              };
            }"#,
        );
        serde_json::from_value(parts).expect("the page says where they are")
    };
    let wide = measure();
    assert!(wide.gap > 4.0, "{wide:?}");
    assert!(wide.gap < 8.0, "{wide:?}");
    bar.evaluate("(element) => { element.style.width = '300px'; }");
    let narrow = measure();
    assert!(
        narrow.pills_width < wide.pills_width - 1.0,
        "{wide:?}, {narrow:?}"
    );
    assert!(
        (narrow.time_width - wide.time_width).abs() < 1.0,
        "{wide:?}, {narrow:?}"
    );
    assert!(narrow.room_after > 0.0, "{narrow:?}");
    bar.evaluate("(element) => { element.style.width = ''; }");
}

/// Holds the next message back until `let_message_through`. Then the agent of this session has it.
#[track_caller]
fn hold_message(page: &Page, session: &str) {
    page.evaluate_with(
        "(sessionId) => {
          const gate = new Promise((resolve) => { window.__openSendGate = resolve; });
          window.__sentArtifact = null;
          window.electronAPI.localArtifacts.send = async (_taskId, input, projectId) => {
            window.__sentArtifact = { artifactId: input.artifactId, projectId };
            await gate;
            return { outcome: 'sent', sessionId };
          };
        }",
        session,
    );
}

#[track_caller]
fn let_message_through(page: &Page) {
    page.evaluate("() => { window.__openSendGate(); }");
}

/// The core says that the turn which read that message has ended.
#[track_caller]
fn end_turn_of_message(page: &Page, session: &str) {
    page.evaluate_with(
        "([taskId, sessionId]) => {
          window.__mockEndArtifactBuild({ ...window.__sentArtifact, taskId, sessionId });
        }",
        [TASK, session],
    );
}

#[track_caller]
fn send_message(page: &Page, text: &str) {
    let field = page.get_by_test_id(FIELD);
    field.fill(text);
    field.press("Enter");
}

/// The names that the Artifacts button had since somebody began to look.
#[track_caller]
fn names_seen(page: &Page) -> Value {
    page.evaluate("() => window.__namesSeen")
}

/// It works from the moment the first message is sent, and does not wait for somebody before that.
fn works_from_the_first_message(page: &Page) {
    set_activity(page, DESIGNER, "idle");
    expect_badge(page, "attention");
    patch_designer(page, &json!({ "hasUserInput": false }));
    expect_gone(page, AGENT_BAR);
    hold_message(page, DESIGNER);
    send_message(page, "Bigger title");
    expect_shown(page, AGENT_BAR);
    expect_badge(page, "running");
    // A question of its own still shows.
    set_activity(page, DESIGNER, "permission");
    expect_badge(page, "attention");
    set_activity(page, DESIGNER, "idle");
    expect_badge(page, "running");

    // From here on a single frame in which it waits is a fault. The name of the button tells of it, because the button stays when
    // its mark is drawn anew.
    page.get_by_test_id(TOGGLE).evaluate(
        "(element) => {
          window.__namesSeen = [];
          new MutationObserver(() => { window.__namesSeen.push(element.getAttribute('aria-label') ?? ''); })
            .observe(element, { attributes: true, attributeFilter: ['aria-label'] });
        }",
    );
    // The core says that somebody wrote to it before it answers the send.
    patch_designer(page, &json!({ "hasUserInput": true }));
    let_message_through(page);
    expect_gone(page, SENDING);
    set_activity(page, DESIGNER, "thinking");
    expect_badge(page, "running");
    assert_eq!(names_seen(page), json!([]));

    set_activity(page, DESIGNER, "idle");
    end_turn_of_message(page, DESIGNER);
    expect_badge(page, "attention");
    set_activity(page, DESIGNER, "thinking");
    set_designer(page, &Value::Null);
}

/// Without a Design agent chosen a message goes to the task's agent, and the one that runs goes on waiting.
fn message_to_the_other_agent(page: &Page) {
    set_activity(page, DESIGNER, "idle");
    expect_badge(page, "attention");
    // What looks at the name of the button is still there.
    page.evaluate("() => { window.__namesSeen = []; }");
    hold_message(page, SESSION);
    send_message(page, "Smaller title");
    expect_shown(page, SENDING);
    poll(|| page.evaluate("() => window.__sentArtifact")).until(|sent| !sent.is_null());
    expect_badge(page, "attention");
    expect(&page.get_by_test_id(TOGGLE)).to_have_accessible_name(BUTTON_WAITING);
    // It was still on its way during that look.
    expect_shown(page, SENDING);
    let_message_through(page);
    expect_gone(page, SENDING);
    expect_badge(page, "attention");
    assert_eq!(names_seen(page), json!([]));
    end_turn_of_message(page, SESSION);
    set_activity(page, DESIGNER, "thinking");
    expect_badge(page, "running");
}

/// The terminal opens below the bar. Its height is one for all tasks.
fn drawer_and_its_height(page: &Page) {
    let height = || {
        page.get_by_test_id(AGENT_BODY)
            .evaluate("(element) => Math.round(element.getBoundingClientRect().height)")
    };
    click(page, AGENT_BAR);
    expect_attribute(page, AGENT_BAR, "aria-expanded", "true");
    expect_attribute(page, AGENT_PANE, "data-session-id", DESIGNER);
    poll(height).to_be(280);

    let (x, y) = page
        .get_by_test_id("artifact-agent-drawer-resize")
        .bounding_box()
        .middle();
    page.mouse_move(x, y);
    page.mouse_down();
    page.mouse_move_in(x, y - 60.0, 4);
    // In the app the canvas is a page of its own, which would take the mouse that is over it. So a shield has to lie there.
    let under_mouse = || {
        page.evaluate_with(
            "([x, y]) => document.elementFromPoint(x, y)?.getAttribute('data-testid') ?? null",
            [x, y - 60.0],
        )
    };
    let shield = "artifact-agent-drawer-resize-shield";
    poll(under_mouse).to_be(shield);
    page.mouse_move_in(x, y - 100.0, 4);
    page.mouse_up();
    expect_gone(page, shield);
    poll(height).to_be(380);
    poll(|| {
        page.evaluate(
            "() => window.__zustandStores.config.getState().config.artifacts?.drawerHeight ?? null",
        )
    })
    .to_be(380);

    click(page, AGENT_BAR);
    expect_gone(page, AGENT_BODY);
    expect_attribute(page, AGENT_BAR, "aria-expanded", "false");
    click(page, AGENT_BAR);
    poll(height).to_be(380);
}

/// Above a high terminal there is no room for the pictures of the Timeline.
fn timeline_above_the_terminal(page: &Page) {
    stub_viewer(page);
    click(page, SHOW_TIMELINE);
    expect_attribute(page, SLIDER, "aria-valuetext", "v3");
    expect_gone(page, "artifact-timeline-card");
    page.get_by_test_id(AGENT_PANE)
        .locator(".xterm-helper-textarea")
        .focus();
    // A click takes the keyboard from the terminal.
    click(page, SLIDER);
    expect_attribute(page, SLIDER, "aria-valuetext", "v2");
    page.press("ArrowLeft");
    expect_attribute(page, SLIDER, "aria-valuetext", "v1");
    page.get_by_test_id("artifact-timeline-prompt-text")
        .click_with(Click {
            count: 2,
            position: Some((20.0, 12.0)),
            ..Click::default()
        });
    let marked = page.evaluate("() => window.getSelection()?.toString().trim()");
    assert_ne!(marked, "", "the prompt cannot be marked");
    page.press("Escape");
    expect_gone(page, TIMELINE);
}

fn task_agent_takes_the_bar(page: &Page) {
    expect_badge(page, "running");
    patch_designer(page, &json!({ "status": "exited" }));
    expect_gone(page, BADGE);
    expect_words(page, AGENT_BAR, "Task's agent");
    expect_gone(page, TURN_TIME);
    expect(&runs_on(page)).to_have_texts(&["Claude"]);
    expect_attribute(page, AGENT_BAR, "aria-expanded", "false");
    expect_gone(page, AGENT_BODY);
    click(page, AGENT_BAR);
    expect_attribute(page, AGENT_PANE, "data-session-id", SESSION);
}

fn no_agent_left(page: &Page) {
    patch_session(page, SESSION, &json!({ "status": "exited" }));
    expect_gone(page, "artifact-agent-drawer");
    expect_words(
        page,
        "artifact-no-agent",
        "Set up an agent to draw or send notes",
    );
    // Nobody can mark anything now, and the keys for the zoom still work.
    expect_pressed(page, FIT_WIDTH, false);
    press_in_view(page, "4");
    expect_pressed(page, FIT_WIDTH, true);
    // Also in the canvas, which is told of those keys and of no tool's.
    let sent_keys = || {
        page.evaluate(
            "() => {
              const sent = window.__viewerStub.toolKeys.at(-1);
              if (sent === undefined) return 'none sent';
              const { combos, zoom } = JSON.parse(sent);
              return { combos, zoom };
            }",
        )
    };
    poll(sent_keys).to_be(json!({
        "combos": {}, "zoom": { "reset": "3", "width": "4", "view": "5" },
    }));
    click(page, "artifact-choose-agent");
    let settings = || {
        page.evaluate(
            "() => {
              const { settingsOpen, lastSettingsTab } = window.__zustandStores.config.getState();
              return { settingsOpen, lastSettingsTab };
            }",
        )
    };
    poll(settings).to_be(json!({ "settingsOpen": true, "lastSettingsTab": "artifacts" }));
}

/// Where the canvas came to rest, which is not where it opened.
fn view_event() -> Value {
    json!({ "type": "view", "x": 12, "y": -340, "zoom": 0.7 })
}

/// The same as the viewer is told of it.
const PLACE_IN_SHOW: &str = r#""view":{"x":12,"y":-340,"zoom":0.7}"#;

#[track_caller]
fn expect_kept_zoom(page: &Page, zoom: f64) {
    poll(|| kept_place(page)["zoom"].clone()).to_be(zoom);
}

fn hidden_window_keeps_place() {
    let page = open_task(&one(), &[]);
    open_canvas(&page);
    push(&page, &view_event());
    expect_kept_zoom(&page, 0.7);

    // A change of the project keeps a window with an open Browser pane: it is hidden, and its canvas is taken down.
    let retain = |tasks: &[&str]| {
        page.evaluate_with(
            "([project, tasks]) => {
              window.__zustandStores.window.getState().retainWindows(project, tasks);
            }",
            json!([PROJECT, tasks]),
        );
    };
    retain(&[TASK]);
    expect_gone(&page, VIEWER);
    retain(&[]);
    stub_viewer(&page);
    poll(|| viewer(&page, "shown")).until(|shown| holds(shown, PLACE_IN_SHOW));
}

/// Whether a text of the page has these words.
fn holds(text: &Value, words: &str) -> bool {
    text.as_str().is_some_and(|text| text.contains(words))
}

/// All that the viewer was asked to show, in its order.
#[track_caller]
fn shown_codes(page: &Page) -> Vec<String> {
    page.read("() => window.__viewerStub.shownAll", ())
}

fn which_shows_carry_a_place() {
    set_timeout(45_000);
    let page = open_task(&one(), &[]);
    click(&page, TOGGLE);
    page.get_by_test_id(CARD).first().click();
    expect_text(&page, CHIP, "v3");
    stub_viewer(&page);
    poll(|| shown_codes(&page).len()).until(|count| *count > 0);
    push(&page, &view_event());
    expect_kept_zoom(&page, 0.7);

    // A new save has none, so the viewer stays where it is.
    let before = shown_codes(&page).len();
    agent_saves_version_4(&page, 2);
    expect_text(&page, CHIP, "v4");
    poll(|| shown_codes(&page).len()).until(|count| *count > before);
    let codes = shown_codes(&page);
    let later = &codes[before..];
    assert!(
        later.iter().any(|code| code.contains(r#""version":4"#)),
        "{later:?}"
    );
    for code in later {
        assert!(
            !code.contains(r#""view":"#),
            "a save moves the view: {code}"
        );
    }

    // Neither has a version that somebody chose in the Timeline.
    let before = shown_codes(&page).len();
    click(&page, SHOW_TIMELINE);
    expect_shown(&page, TIMELINE);
    page.press("ArrowLeft");
    expect_text(&page, CHIP, "v3");
    poll(|| shown_codes(&page).len()).until(|count| *count > before);
    for code in &shown_codes(&page)[before..] {
        assert!(
            !code.contains(r#""view":"#),
            "a pick moves the view: {code}"
        );
    }

    // The page inside the viewer loads again, and has forgotten where it was.
    let before = shown_codes(&page).len();
    page.get_by_test_id(VIEWER)
        .evaluate("(element) => { element.dispatchEvent(new Event('dom-ready')); }");
    poll(|| shown_codes(&page).len()).until(|count| *count > before);
    let reloaded = shown_codes(&page).pop().unwrap_or_default();
    assert!(reloaded.contains(PLACE_IN_SHOW), "{reloaded}");
}

/// For the picture of a message the canvas moves to its marks, and back.
fn place_after_a_picture() {
    set_timeout(45_000);
    let page = open_task(&one(), &[]);
    click(&page, TOGGLE);
    page.get_by_test_id(CARD).first().click();
    expect_text(&page, CHIP, "v3");
    stub_viewer(&page);
    push(&page, &view_event());
    expect_kept_zoom(&page, 0.7);

    page.evaluate("() => { window.__viewerStub.returnedView = { x: 7, y: -55, zoom: 0.42 }; }");
    send_message(&page, "Say the total on the button");
    poll(|| viewer(&page, "picture")).to_be(json!(["showMarks", "returnFromMarks"]));
    let returned = json!({ "x": 7, "y": -55, "zoom": 0.42 });
    poll(|| kept_place(&page)).until(|place| matches(place, &returned));

    // One that did not move is not put back, and keeps its place.
    page.evaluate(
        "() => {
          const stub = window.__viewerStub;
          stub.picture.length = 0;
          stub.marksMoved = false;
          stub.returnedView = { x: 1, y: 1, zoom: 0.11 };
        }",
    );
    send_message(&page, "A second note");
    poll(|| viewer(&page, "picture")).to_be(json!(["showMarks"]));
    expect(&page.get_by_test_id(FIELD)).to_have_value("");
    assert_matches(&kept_place(&page), &returned);
}

/// What the page asked to open in windows of their own.
#[track_caller]
fn opened_windows(page: &Page) -> Vec<Value> {
    page.read(
        "() => window.__mockPopOut.getCalls().filter((call) => call.type === 'open')",
        (),
    )
}

fn open_in_new_window() {
    let page = open_task(&one(), &[]);
    click(&page, TOGGLE);
    // The button is in the header of the task in every view, and never on the canvas.
    let pop_out = page.get_by_test_id(TITLE_BAR).get_by_test_id(POP_OUT);
    expect(&page.get_by_test_id(CARD).first()).to_be_visible();
    expect(&pop_out).to_be_visible();
    page.get_by_test_id(CARD).first().click();
    expect(&page.get_by_test_id(VIEW).get_by_test_id(POP_OUT)).to_have_count(0);
    let neighbor =
        pop_out.evaluate("(button) => button.nextElementSibling?.getAttribute('data-testid')");
    assert_eq!(neighbor, "task-detail-maximize");
    stub_viewer(&page);
    click(&page, CHIP);
    versions(&page).having_text("v2").click();
    expect_words(&page, CHIP, "v2");
    push(
        &page,
        &json!({ "type": "view", "x": 12, "y": 34, "zoom": 0.5 }),
    );
    expect_kept_zoom(&page, 0.5);

    pop_out.click();
    poll(|| opened_windows(&page).len()).to_be(1);
    let with_view = window_params(&[
        ("artifactsView", json!(true)),
        ("artifactId", json!("art-pricing")),
        ("version", json!(2)),
        ("place", json!({ "x": 12, "y": 34, "zoom": 0.5 })),
    ]);
    assert_matches(
        &opened_windows(&page)[0],
        &json!({ "kind": "task-detail", "params": with_view }),
    );

    // From the terminal it names the task alone, so that the window opens on the terminal.
    click(&page, TOGGLE);
    expect_gone(&page, VIEW);
    pop_out.click();
    poll(|| opened_windows(&page).len()).to_be(2);
    assert_eq!(opened_windows(&page)[1]["params"], window_params(&[]));
    click(&page, TOGGLE);
    expect_shown(&page, VIEW);

    reads_view_back(&page);
}

/// The window of its own saved another view, so the board reads it again once that window closes.
fn reads_view_back(page: &Page) {
    let windows_are = |keys: &[String]| {
        page.evaluate_with("(keys) => { window.__mockFirePopOutChanged(keys); }", keys);
    };
    let is_open = || {
        page.evaluate_with(
            "(task) => window.__zustandStores.session.getState().artifactsOpenTasks.has(task)",
            TASK,
        )
    };
    let card = card(page, TASK);
    let outline = || pattern("border-fg-faint", "");
    // A card also has the outline while its session is the chosen one, so none is chosen.
    page.evaluate("() => { window.__zustandStores.session.setState({ activeSessionId: null }); }");
    expect(&card).not().to_have_class(outline());
    windows_are(&[format!("task-detail:{PROJECT}:{TASK}")]);
    // The card keeps the outline of an open window.
    expect(&card).to_have_class(outline());
    page.evaluate_with(
        "([task, project]) => window.electronAPI.tasks.setDetailViewState(
          task, JSON.stringify({ artifactsOpen: false }), project,
        )",
        [TASK, PROJECT],
    );
    assert_eq!(is_open(), true);
    windows_are(&[]);
    poll(is_open).to_be(false);
    expect(&card).not().to_have_class(outline());
}

/// macOS draws the buttons of the window itself, so there is nothing that a line could divide. A task that runs has another header
/// than one that has not started.
fn own_window_on_each_system() {
    for (task, divider) in [
        (TASK, "task-detail-controls-divider"),
        (TODO, "edit-titlebar-divider"),
    ] {
        for (platform, drawn) in [("darwin", 0), ("win32", 1)] {
            let params =
                window_params(&[("taskId", json!(task)), ("taskTitle", json!("Sample task"))]);
            let system = format!("window.__mockPlatform = '{platform}';");
            let page = open_window(&two(), &params, &[&system], &[]);
            expect_shown(&page, TOGGLE);
            expect_count(&page, "popout-close", drawn);
            expect_count(&page, divider, drawn);
        }
    }
}

/// The parts follow each other in one window.
fn whole_task_in_own_window() {
    set_timeout(45_000);
    let params = window_params(&[
        ("artifactsView", json!(true)),
        ("artifactId", json!("art-pricing")),
        ("version", json!(2)),
    ]);
    let page = open_window(&two(), &params, &[], &[]);
    let terminal = page.get_by_test_id(WINDOW).locator(".xterm");

    header_of_own_window(&page);
    agent_shows_in_own_window(&page);
    timeline_in_own_window(&page);

    // The button shows the terminal of the agent, which keeps Escape for itself.
    click(&page, TOGGLE);
    expect_gone(&page, VIEW);
    expect(&terminal).to_have_count(1);
    terminal.locator(".xterm-helper-textarea").focus();
    page.press("Escape");
    assert_eq!(window_closes(&page), 0);
    expect_shown(&page, WINDOW);

    pane_in_own_window(&page);

    // A second press comes back to the same artifact.
    click(&page, TOGGLE);
    expect_shown(&page, CHIP);

    // A move to another column with an agent shows the terminal here too.
    move_task(&page, "lane-executing");
    expect_gone(&page, VIEW);
    expect(&terminal).to_have_count(1);
    click(&page, TOGGLE);
    expect_shown(&page, CHIP);

    saves_as_it_closes(&page);

    // With nothing left to close, Escape closes the window.
    let_go_of_keyboard(&page);
    page.press("Escape");
    poll(|| window_closes(&page)).to_be(1);
}

fn header_of_own_window(page: &Page) {
    stub_viewer(page);
    expect_words(page, CHIP, "v2");
    expect_count(page, TITLE_BAR, 1);
    expect_words(page, TITLE_BAR, "Artifacts task");
    expect_gone(page, POP_OUT);
    expect_gone(page, "task-detail-maximize");
    expect_gone(page, "task-detail-close");
    let bar = page.get_by_test_id(TITLE_BAR).try_bounding_box();
    let frame = page.get_by_test_id(WINDOW).try_bounding_box();
    // The task fills the window.
    assert!(bar.is_some_and(|bar| bar.y < 4.0), "{bar:?}");
    assert!(frame.is_some_and(|frame| frame.width > 1190.0), "{frame:?}");
    assert!(frame.is_some_and(|frame| frame.height > 810.0), "{frame:?}");

    // The core is told that the task is in this window.
    let owner = || {
        page.evaluate_with(
            "(key) => window.electronAPI.taskDetailOwnership.__owners[key]?.host ?? null",
            format!("{PROJECT}:{TASK}"),
        )
    };
    poll(owner).to_be("task-pop-out");

    // The buttons are those of the system's window.
    let button = |name: &'static str| {
        page.get_by_test_id(TITLE_BAR)
            .get_by_role(&Role::named("button", name))
            .click();
    };
    button("Minimize");
    assert_eq!(page.evaluate("() => window.__windowMinimizes"), 1);
    button("Maximize");
    assert_eq!(page.evaluate("() => window.__windowMaximizes"), 1);
    click(page, "popout-close");
    poll(|| window_closes(page)).to_be(1);
    page.evaluate("() => { window.__windowCloses = 0; }");
}

fn agent_shows_in_own_window(page: &Page) {
    agent_shows(page, "art-notes", None);
    expect_words(page, VIEW, "Release notes");
    agent_shows(page, "art-pricing", None);
    expect_words(page, VIEW, "Pricing page");
    stub_viewer(page);
    click(page, CHIP);
    versions(page).having_text("v2").click();
    expect_words(page, CHIP, "v2");
    expect_gone(page, VERSION);
}

fn timeline_in_own_window(page: &Page) {
    click(page, SHOW_TIMELINE);
    expect_attribute(page, SLIDER, "aria-valuetext", "v2");
    page.press("ArrowLeft");
    expect_attribute(page, SLIDER, "aria-valuetext", "v1");
    // The keys for the zoom work meanwhile.
    page.press("4");
    expect_pressed(page, FIT_WIDTH, true);
    // Escape closes the Timeline and not the window.
    page.press("Escape");
    expect_gone(page, TIMELINE);
    assert_eq!(window_closes(page), 0);
}

/// The main window leaves the Browser pane of this task to this window. That of another task is not for it.
fn pane_in_own_window(page: &Page) {
    let open_pane = |task: &str| {
        page.evaluate_with(
            "([project, task]) => { window.__mockBrowser.emitPaneOpenRequest(project, task); }",
            [PROJECT, task],
        );
    };
    // Without an address the pane shows that it is empty.
    let pane = page
        .get_by_test_id(WINDOW)
        .get_by_test_id("browser-empty-state");
    open_pane(TODO);
    let open =
        page.evaluate("() => [...window.__zustandStores.session.getState().browserOpenTasks]");
    assert_eq!(open, json!([]));
    open_pane(TASK);
    expect(&pane).to_be_visible();
    page.evaluate_with(
        "([project, task]) => { window.__mockBrowser.emitPaneCloseRequest(project, [task]); }",
        [PROJECT, TASK],
    );
    expect(&pane).to_have_count(0);
}

/// A change of the view is saved a little later. A window that is closed from outside before that saves it at once.
fn saves_as_it_closes(page: &Page) {
    stub_viewer(page);
    // All of it in one call, so that the later save cannot come between the change and the end.
    let written = page.evaluate_with(
        r#"async (task) => {
          const { tasks } = window.electronAPI;
          const calls = [];
          const save = tasks.setDetailViewState;
          tasks.setDetailViewState = (...args) => {
            calls.push(args);
            return save(...args);
          };
          window.__pushViewerEvent({ type: 'view', x: 5, y: 6, zoom: 0.3 });
          const deadline = Date.now() + 2000;
          while (window.__zustandStores.session.getState().artifactsPlace[task]?.zoom !== 0.3) {
            if (Date.now() > deadline) throw new Error('The view change never reached the store.');
            await new Promise((resolve) => setTimeout(resolve, 10));
          }
          const before = calls.length;
          window.dispatchEvent(new Event('beforeunload'));
          const atEnd = calls.slice(before);
          tasks.setDetailViewState = save;
          return atEnd.map(([taskId, state, projectId]) => (
            { taskId, hasPlace: JSON.stringify(state).includes('"zoom":0.3'), projectId }
          ));
        }"#,
        TASK,
    );
    assert_eq!(
        written,
        json!([{ "taskId": TASK, "hasPlace": true, "projectId": PROJECT }])
    );
}

fn delete_previous_and_artifact() {
    set_timeout(45_000);
    let page = open_task(&two(), &[]);
    click(&page, TOGGLE);
    let cards = page.get_by_test_id(CARD);
    expect(&cards).to_have_count(2);
    cards.having_text("Pricing page").click();
    expect_text(&page, CHIP, "v3");
    let rows = versions(&page);

    // The question says how many go, and a cancel keeps them.
    click(&page, CHIP);
    click(&page, "artifact-delete-previous");
    expect_words(&page, CONFIRM, "Delete v1 through v2?");
    expect_words(&page, CONFIRM, "Removes every version before v3");
    click(&page, CONFIRM_NO);
    expect_gone(&page, CONFIRM);
    expect(&rows).to_have_count(3);

    click(&page, "artifact-delete-previous");
    click(&page, CONFIRM_YES);
    expect_gone(&page, CONFIRM);
    expect(&rows).to_have_count(1);
    expect(&rows.first()).to_contain_text("v3");
    expect_text(&page, CHIP, "v3");
    // Nothing is older than the only one, so the menu no longer offers it.
    expect_gone(&page, "artifact-delete-previous");

    // The whole artifact goes from the menu of its name.
    page.press("Escape");
    expect_gone(&page, VERSIONS);
    click(&page, NAME);
    expect_shown(&page, NAME_MENU);
    click(&page, "artifact-delete");
    expect_words(&page, CONFIRM, "Delete Pricing page?");
    // Without an Original only its versions are named.
    expect_words(&page, CONFIRM, "Removes every version (");
    expect(&page.get_by_test_id(CONFIRM))
        .not()
        .to_contain_text("original");
    click(&page, CONFIRM_YES);
    expect_gone(&page, CONFIRM);
    expect_gone(&page, VERSIONS);
    expect_shown(&page, OVERVIEW);
    expect(&cards).to_have_count(1);
    expect(&cards.first()).to_contain_text("Release notes");
}

/// The versions that the page asked to publish.
#[track_caller]
fn published_versions(page: &Page) -> Vec<u32> {
    page.read(
        "() => (window.__mockArtifactPublishes ?? []).map((entry) => entry.version)",
        (),
    )
}

/// The core says how the publishing of the canvas ended.
#[track_caller]
fn end_publish(page: &Page, end: &Value) {
    page.evaluate_with(
        "(end) => { window.__mockEndArtifactPublish({ artifactId: 'art-pricing', ...end }); }",
        end,
    );
}

#[track_caller]
fn expect_publish(page: &Page, state: &str) {
    expect_attribute(page, PUBLISH, "data-publish-state", state);
}

fn publish() {
    set_timeout(60_000);
    let page = open_task(&one(), &[]);
    let address = "https://claude.ai/artifact/AbCdEf123456";
    let toasts = page.get_by_test_id("toast");
    click(&page, TOGGLE);
    page.get_by_test_id(CARD)
        .having_text("Pricing page")
        .click();

    // There is no button until a Design agent can publish.
    expect_text(&page, CHIP, "v3");
    expect_gone(&page, PUBLISH);
    set_designer(&page, &designer());
    expect_publish(&page, "publish");
    expect_text(&page, PUBLISH, "Publishv3");

    // While the button shows how it ended, no notice says it once more.
    click(&page, PUBLISH);
    expect_publish(&page, "publishing");
    poll(|| published_versions(&page)).to_be([3]);
    end_publish(&page, &json!({ "outcome": "published", "url": address }));
    expect_publish(&page, "published");
    expect_text(&page, PUBLISH, "Publishedv3");
    assert_eq!(toast_count_right_now(&page, ""), 0);
    click(&page, CHIP);
    let mark = "artifact-version-published";
    expect(&versions(&page).having_text("v3").get_by_test_id(mark)).to_have_count(1);
    expect_count(&page, mark, 1);
    pick_version(&page, "v2");
    expect_publish(&page, "publish");
    expect_text(&page, PUBLISH, "Publishv2");

    // A failure is a notice with the reason, and Retry asks again.
    click(&page, PUBLISH);
    poll(|| published_versions(&page)).to_be([3, 2]);
    end_publish(&page, &json!({ "outcome": "failed", "failure": "no-link" }));
    expect_publish(&page, "publish");
    let failure = toasts.having_text("Couldn't publish Pricing page");
    expect(&failure.get_by_test_id("toast-title-tag")).to_have_text("v2");
    expect(&failure.get_by_test_id("toast-body"))
        .to_contain_text(r#""Artifacts task". The Designer finished without a link."#);
    failure.get_by_test_id("toast-action").click();
    poll(|| published_versions(&page)).to_be([3, 2, 2]);
    expect_publish(&page, "publishing");

    // While the button is not on screen, a notice tells of the page.
    click(&page, BACK);
    expect(&page.get_by_test_id(CARD).having_text("Pricing page")).to_be_visible();
    end_publish(&page, &json!({ "outcome": "published", "url": address }));
    let success = toasts.having_text("Published Pricing page");
    expect(&success.get_by_test_id("toast-title-tag")).to_have_text("v2");
    let share = page.get_by_test_id("artifact-card-published");
    expect(&share).to_have_count(1);
    share.click();
    poll(|| page.evaluate("() => window.__openedExternalUrls ?? []")).to_be(json!([address]));
    // The click opened the page and not the artifact.
    expect_shown(&page, OVERVIEW);
}

fn changes_from_outside() {
    set_timeout(45_000);
    let page = open_task(&two(), &[]);
    click(&page, TOGGLE);
    let cards = page.get_by_test_id(CARD);
    cards.having_text("Pricing page").click();
    expect_text(&page, CHIP, "v3");

    // A new save comes on screen, also when somebody had chosen an older version.
    click(&page, CHIP);
    pick_version(&page, "v1");
    expect_text(&page, CHIP, "v1");
    agent_saves_version_4(&page, 2);
    expect_text(&page, CHIP, "v4");

    // The version on screen is deleted, and the newest that is left comes.
    click(&page, CHIP);
    pick_version(&page, "v3");
    expect_text(&page, CHIP, "v3");
    click(&page, CHIP);
    let third = versions(&page).having_text("v3");
    third.get_by_test_id(VERSION_DELETE).click();
    click(&page, CONFIRM_YES);
    expect_gone(&page, CONFIRM);
    expect_text(&page, CHIP, "v4");
    expect(&third).to_have_count(0);
    page.press("Escape");
    expect_gone(&page, VERSIONS);

    // The whole artifact is deleted elsewhere.
    page.evaluate_with(
        "([task, project]) => window.electronAPI.localArtifacts.delete(task, 'art-pricing', project)",
        [TASK, PROJECT],
    );
    expect_shown(&page, OVERVIEW);
    expect_gone(&page, CHIP);
    expect(&cards).to_have_count(1);
    expect(&cards.first()).to_contain_text("Release notes");
}

/// Each message goes to the agent of the task at once.
#[track_caller]
fn messages_reach_agent(page: &Page) {
    page.evaluate_with(
        "(sessionId) => {
          window.electronAPI.localArtifacts.send = async () => ({ outcome: 'sent', sessionId });
        }",
        SESSION,
    );
}

fn turn_without_a_save() {
    let page = open_task(&one(), &[]);
    click(&page, TOGGLE);
    click(&page, CARD);
    expect_text(&page, CHIP, "v3");
    messages_reach_agent(&page);
    set_activity(&page, SESSION, "thinking");
    send_message(&page, "Bigger title");
    expect_words(&page, CHIP, "v4");

    // The turn that ran as the message came ends. The agent reads it in the next one, so the core says of no end.
    set_activity(&page, SESSION, "idle");
    set_activity(&page, SESSION, "thinking");
    expect_words(&page, CHIP, "v4");

    // Somebody may only have asked something, so a turn without a save is no failure.
    set_activity(&page, SESSION, "idle");
    end_build(&page, "art-pricing", SESSION);
    expect_text(&page, CHIP, "v3");
    expect(&page.get_by_test_id(VIEW).get_by_text("without saving")).to_have_count(0);

    agent_saves_version_4(&page, 2);
    expect_text(&page, CHIP, "v4");
}

fn move_shows_terminal() {
    set_timeout(30_000);
    let page = open_task(&one(), &[]);
    open_canvas(&page);
    move_task(&page, "lane-executing");
    expect_gone(&page, VIEW);
    expect(&page.get_by_test_id(WINDOW).locator(".xterm")).to_have_count(1);
    expect_shown(&page, WINDOW);
    // The view opens again on the artifact it had.
    click(&page, TOGGLE);
    expect_text(&page, CHIP, "v3");

    // Another place in the same column is no such move.
    move_task(&page, "lane-executing");
    expect_shown(&page, VIEW);
}

/// The titles of the tasks that the page asked to open in windows of their own.
#[track_caller]
fn opened_titles(page: &Page) -> Vec<String> {
    page.read(
        "() => window.__mockPopOut.getCalls()
          .filter((call) => call.type === 'open').map((call) => call.params.taskTitle)",
        (),
    )
}

fn pop_out_with_unsaved_edits() {
    let page = open_board(&json!({}));
    click_card(&page, TODO);
    let confirm = page.get_by_test_id("task-detail-unsaved-confirm");
    let save = "task-detail-unsaved-confirm-confirm";
    let title = page
        .get_by_test_id(WINDOW)
        .get_by_role(&Role::of("textbox"))
        .first();
    expect_shown(&page, FORM);
    title.fill("Renamed task");

    click(&page, POP_OUT);
    expect(&confirm).to_be_visible();
    assert_eq!(opened_titles(&page), Vec::<String>::new());
    confirm
        .get_by_role(&Role::named("button", "Keep editing"))
        .click();
    expect(&confirm).to_have_count(0);
    expect_shown(&page, FORM);
    assert_eq!(opened_titles(&page), Vec::<String>::new());

    // Counts each save of a task, and can let the next one fail.
    page.evaluate(
        "() => {
          window.__updateCalls = 0;
          window.__failUpdates = false;
          const { tasks } = window.electronAPI;
          const realUpdate = tasks.update.bind(tasks);
          tasks.update = (...args) => {
            window.__updateCalls += 1;
            if (window.__failUpdates) return Promise.reject(new Error('mock save failure'));
            return realUpdate(...args);
          };
        }",
    );
    let saves = || page.evaluate("() => window.__updateCalls");
    let saved_title = || {
        page.evaluate_with(
            "async (id) => (await window.electronAPI.tasks.list()).find((task) => task.id === id)?.title",
            TODO,
        )
    };

    // Discard opens the window with the title that is saved, and saves nothing.
    click(&page, POP_OUT);
    click(&page, "task-detail-unsaved-discard");
    expect(&confirm).to_have_count(0);
    poll(|| opened_titles(&page)).to_be(["Unstarted task"]);
    assert_eq!(saves(), 0);
    assert_eq!(saved_title(), "Unstarted task");

    // A save that fails opens no window, and what was typed stays.
    expect(&title).to_have_value("Renamed task");
    page.evaluate("() => { window.__failUpdates = true; }");
    click(&page, POP_OUT);
    click(&page, save);
    poll(saves).to_be(1);
    expect(&confirm).to_have_count(0);
    expect_shown(&page, FORM);
    expect(&title).to_have_value("Renamed task");
    assert_eq!(opened_titles(&page), ["Unstarted task"]);
    assert_eq!(saved_title(), "Unstarted task");

    page.evaluate("() => { window.__failUpdates = false; }");
    click(&page, POP_OUT);
    click(&page, save);
    poll(|| opened_titles(&page)).to_be(["Unstarted task", "Renamed task"]);
    assert_eq!(saved_title(), "Renamed task");
}

fn first_save_waits_for_typing() {
    set_timeout(45_000);
    let page = open_task(&json!({}), &[]);
    let typed_in = ".xterm-helper-textarea";
    expect(&page.get_by_test_id(WINDOW).locator(typed_in))
        .timeout(10_000)
        .to_be_focused();

    page.press("a");
    agent_saves(&page, &release_notes(), false);
    // Three seconds without a key count as a pause. These keys go on for longer than that, and each is held for a while.
    for _ in 0..5 {
        page.key_down("b");
        pause(700);
        page.key_up("b");
        expect_gone(&page, VIEW);
    }
    expect(&page.get_by_test_id(CHIP))
        .timeout(10_000)
        .to_have_text("v1");
    expect(&page.get_by_test_id(AGENT_BODY).locator(typed_in))
        .timeout(10_000)
        .to_be_focused();

    // Once somebody closed the view, the next artifact opens nothing.
    click(&page, TOGGLE);
    expect_gone(&page, VIEW);
    agent_saves(&page, &release_notes(), false);
    expect_gone(&page, VIEW);
}

fn first_save_over_empty_view() {
    let page = open_task(&json!({}), &[]);
    click(&page, TOGGLE);
    expect_shown(&page, EMPTY);
    agent_saves(&page, &release_notes(), false);
    expect_text(&page, CHIP, "v1");
}

fn first_save_in_closed_task() {
    let page = open_board(&json!({}));
    card_title(&page, TASK).wait_visible(15_000);
    agent_saves(&page, &release_notes(), false);
    expect_gone(&page, WINDOW);

    click_card(&page, TASK);
    expect_text(&page, CHIP, "v1");
    // Nothing had the keyboard, so the terminal of the agent stays behind its bar.
    expect_attribute(&page, AGENT_BAR, "aria-expanded", "false");
}

fn agent_moves_open_view() {
    let page = open_task(&two(), &[]);
    click(&page, TOGGLE);
    let view = page.get_by_test_id(VIEW);
    // Without a version it is the newest one.
    agent_shows(&page, "art-notes", None);
    expect(&view.get_by_text("Release notes").first()).to_be_visible();
    expect_text(&page, CHIP, "v1");
    agent_shows(&page, "art-pricing", Some(2));
    expect(&view.get_by_text("Pricing page").first()).to_be_visible();
    expect_text(&page, CHIP, "v2");
    expect_count(&page, WINDOW, 1);
}

fn pdf_version() {
    let mut brief = pricing();
    brief["versions"][2]["pdf"] = json!("Project brief.pdf");
    let page = open_task(&of_task(&[brief]), &[]);
    open_canvas(&page);
    push(&page, &json!({ "type": "ready" }));
    poll(|| viewer(&page, "shown")).until(|shown| holds(shown, r#""pdf":"Project brief.pdf""#));
    expect_shown(&page, FIELD);
    expect_gone(&page, DRAW);

    // The keys for the zoom do nothing here. A key that is taken calls the viewer before its press ends, so one look is enough.
    for keys in ["3", "4", "5", "ControlOrMeta+0"] {
        press_in_view(&page, keys);
    }
    assert_eq!(
        zoom_presses(&page),
        json!({ "resets": 0, "widthFits": 0, "fits": 0 })
    );

    // On a version that is no PDF they work again.
    click(&page, CHIP);
    versions(&page).having_text("v2").click();
    expect_gone(&page, VERSION);
    expect_shown(&page, FIT_WIDTH);
    press_in_view(&page, "4");
    expect_pressed(&page, FIT_WIDTH, true);
    assert_eq!(
        zoom_presses(&page),
        json!({ "resets": 0, "widthFits": 1, "fits": 0 })
    );
}

/// The prompt of the version that is chosen in the Timeline.
const PROMPT: &str = "artifact-timeline-prompt-text";

fn timeline_cards(page: &Page) -> Locator {
    page.get_by_test_id("artifact-timeline-card")
}

#[track_caller]
fn expect_chosen(page: &Page, name: &str) {
    let chosen = page.locator(r#"[data-testid="artifact-timeline-card"][aria-pressed="true"]"#);
    expect(&chosen).to_contain_text(name);
}

/// The parts follow each other in one Timeline.
fn timeline() {
    set_timeout(60_000);
    let mut sketched = pricing();
    sketched["original"] = json!({
        "kind": "image", "file": "sketch.png", "bytes": 10, "savedAt": "2026-11-30T10:00:00.000Z",
    });
    sketched["versions"][1]["prompt"] = json!(["Make the header blue"]);
    // The task's agent passed the second note on.
    sketched["versions"][2]["prompt"] = json!(["Larger type", "Drop the third plan"]);
    sketched["versions"][2]["promptFrom"] = json!(["owner", "task_agent"]);
    let page = open_task(&of_task(&[sketched]), &[]);
    open_canvas(&page);
    let field = page.get_by_test_id(FIELD);
    let cards = timeline_cards(&page);
    field.fill("Half a thought");

    // It opens on the version on the canvas, in the place of the message.
    click(&page, SHOW_TIMELINE);
    expect_shown(&page, TIMELINE);
    expect(&field).to_be_hidden();
    expect_pressed(&page, SHOW_TIMELINE, true);
    expect(&cards).to_have_count(4);
    expect_chosen(&page, "v3");
    expect_text(&page, PROMPT, "Larger type Drop the third plan");

    timeline_without_motion(&page);
    timeline_steps(&page);
    timeline_escape(&page);

    // Enter keeps the version and sends nothing.
    click(&page, SHOW_TIMELINE);
    cards.having_text("v1").click();
    page.press("Enter");
    expect_gone(&page, TIMELINE);
    expect_text(&page, CHIP, "v1");
    expect(&field).to_have_value("Half a thought");

    // A new version joins the end and moves nothing. A click on the canvas keeps the chosen one.
    click(&page, SHOW_TIMELINE);
    agent_saves_version_4(&page, 3);
    expect(&cards.last()).to_contain_text("v4");
    expect_chosen(&page, "v1");
    push(&page, &json!({ "type": "viewClick" }));
    expect_gone(&page, TIMELINE);
    expect_text(&page, CHIP, "v1");
}

/// With the animations off, nothing moves on its way to the next version.
fn timeline_without_motion(page: &Page) {
    let sliding = || {
        page.get_by_test_id(TIMELINE).evaluate(
            "(element) => [...element.querySelectorAll('*')]
              .filter((child) => /left|width|transform/.test(getComputedStyle(child).transitionProperty)).length",
        )
    };
    poll(sliding).until(|count| count.as_u64().is_some_and(|count| count > 0));
    page.evaluate("() => { document.documentElement.classList.add('no-motion'); }");
    assert_eq!(sliding(), 0);
    page.evaluate("() => { document.documentElement.classList.remove('no-motion'); }");
}

fn timeline_steps(page: &Page) {
    page.press("ArrowLeft");
    expect_chosen(page, "v2");
    expect_text(page, PROMPT, "Make the header blue");
    expect_text(page, CHIP, "v2");
    page.press("ArrowLeft");
    expect_text(page, PROMPT, "No prompt");
    // The Original is the first, and one more press stays there.
    page.press("ArrowLeft");
    page.press("ArrowLeft");
    expect_chosen(page, "Original");
    expect_text(page, PROMPT, "Added from sketch.png");

    // Two presses before anything is drawn are two steps.
    page.evaluate(
        "() => {
          for (let press = 0; press < 2; press += 1) {
            document.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true, cancelable: true }));
          }
        }",
    );
    expect_chosen(page, "v2");
}

/// Escape first closes an open prompt, and then goes back to the version from before the Timeline.
fn timeline_escape(page: &Page) {
    let prompt = page.get_by_test_id(PROMPT);
    let relayed = "artifact-timeline-prompt-relayed";
    click(page, "artifact-timeline-prompt-toggle");
    for _ in 0..3 {
        page.press("ArrowRight");
    }
    let lines = prompt.get_by_role(&Role::of("listitem"));
    expect(&lines).to_have_count(2);
    // Only the note that was passed on says who sent it.
    expect(&prompt.get_by_test_id(relayed)).to_have_count(1);
    expect(&lines.nth(1).get_by_test_id(relayed)).to_have_text("Sent by the task's agent");
    timeline_cards(page).having_text("v1").click();
    expect_text(page, CHIP, "v1");
    page.press("Escape");
    expect(&prompt).to_have_text("No prompt");
    expect_shown(page, TIMELINE);
    page.press("Escape");
    expect_gone(page, TIMELINE);
    expect_text(page, CHIP, "v3");
    expect_shown(page, WINDOW);
    expect(&page.get_by_test_id(FIELD)).to_have_value("Half a thought");
}

/// What the page asked the core to copy.
#[track_caller]
fn copied_pictures(page: &Page) -> Value {
    page.evaluate("() => window.__mockArtifactCopies ?? []")
}

#[track_caller]
fn last_copied(page: &Page) -> Value {
    page.evaluate("() => (window.__mockArtifactCopies ?? []).at(-1)")
}

fn picture_of(version: u32, board: u32) -> Value {
    json!({ "taskId": TASK, "artifactId": "art-pricing", "version": version, "board": board })
}

fn copy_image() {
    set_timeout(45_000);
    let page = open_task(&one(), &[STILL]);
    let menu = page.get_by_test_id("artifact-picture-menu");
    click(&page, TOGGLE);
    let card = page.get_by_test_id(CARD).first();
    expect(&card.get_by_test_id(CARD_STILL)).to_be_visible();

    // A card copies its newest version.
    card.right_click();
    expect(&menu).to_be_visible();
    click(&page, COPY_PICTURE);
    expect(&menu).to_have_count(0);
    expect(&page.get_by_text("Image copied")).to_be_visible();
    assert_eq!(copied_pictures(&page), json!([picture_of(3, 0)]));

    card.click();
    stub_viewer(&page);
    copy_from_the_canvas(&page, &menu);

    // A card of the Timeline copies its version. Escape closes the menu before the Timeline.
    click(&page, SHOW_TIMELINE);
    let second = page.locator(r#"[data-testid="artifact-timeline-card"][data-version="2"]"#);
    expect(&second.locator("img")).to_be_visible();
    second.right_click();
    expect(&menu).to_be_visible();
    page.press("Escape");
    expect(&menu).to_have_count(0);
    expect_shown(&page, TIMELINE);
    second.right_click();
    click(&page, COPY_PICTURE);
    poll(|| last_copied(&page)).to_be(picture_of(2, 0));

    page.evaluate("() => { window.__mockArtifactCopyFails = true; }");
    second.right_click();
    click(&page, COPY_PICTURE);
    expect(&page.get_by_text("Couldn't copy image")).to_be_visible();
}

/// A mark copies its part of a board, and Copy copies the whole of it.
fn copy_from_the_canvas(page: &Page, menu: &Locator) {
    // This mark on the second board waits for its note, and is number 1.
    push(
        page,
        &json!({
            "type": "stroke", "board": 1, "boardTitle": "Plans",
            "points": [{ "x": 10, "y": 20 }, { "x": 110, "y": 70 }],
            "boardWidth": 1280, "boardHeight": 800,
        }),
    );
    let ask_for_menu = |board: u32| {
        push(
            page,
            &json!({ "type": "boardMenu", "board": board, "mark": 1, "x": 40, "y": 60 }),
        );
    };
    ask_for_menu(1);
    expect(menu).to_be_visible();
    // A press in the canvas closes the menu.
    push(page, &json!({ "type": "boardMenuDismiss" }));
    expect(menu).to_have_count(0);
    // The first board has no such mark, so nothing opens there.
    ask_for_menu(0);
    ask_for_menu(1);
    expect(menu).to_be_visible();
    click(page, COPY_PICTURE);
    let mut part = picture_of(3, 1);
    part["crop"] = json!({ "x": 10, "y": 20, "width": 100, "height": 50 });
    poll(|| last_copied(page)).to_be(part);
    push(page, &json!({ "type": "copyBoard", "board": 0 }));
    poll(|| last_copied(page)).to_be(picture_of(3, 0));
}

fn view_over_the_form() {
    set_timeout(30_000);
    let page = open_board(&json!({}));
    click_card(&page, TODO);
    let title = page.get_by_test_id(FORM).locator("input").first();
    title.fill("Unstarted task, renamed");

    click(&page, TOGGLE);
    expect_shown(&page, EMPTY);
    expect_shown(&page, VIEW);
    expect_inert(&page, FORM);

    // Escape leaves the view and the window open.
    let_go_of_keyboard(&page);
    page.press("Escape");
    expect_shown(&page, VIEW);

    click(&page, TOGGLE);
    expect_gone(&page, VIEW);
    expect_usable(&page, FORM);
    expect(&title).to_have_value("Unstarted task, renamed");
}

/// A canvas on the task in To Do.
fn todo_artifact() -> Value {
    let mut artifact = pricing();
    artifact["id"] = json!("art-todo");
    artifact["taskId"] = json!(TODO);
    artifact["name"] = json!("First-run canvas");
    json!({ TODO: [artifact] })
}

/// What the task has from it, and a saved view in which it is open. A first artifact from a Command Terminal leaves that.
fn todo_view_left_open() -> Value {
    let view = json!({ "artifactsOpen": true, "artifactsSelected": "art-todo" });
    json!({
        "local_artifacts": [{
            "id": "art-todo", "name": "First-run canvas", "kind": "canvas", "latestVersion": 3,
            "originalKind": null, "originalUrl": null, "published": null,
            "createdAt": "2026-12-01T10:00:00.000Z", "updatedAt": "2026-12-03T10:00:00.000Z",
        }],
        "detail_view_state": view.to_string(),
    })
}

#[track_caller]
fn expect_on_form(page: &Page) {
    expect_shown(page, FORM);
    expect_usable(page, FORM);
    expect_gone(page, VIEW);
    expect(&page.get_by_test_id(TOGGLE))
        .to_have_accessible_description(pattern("^Show artifacts", ""));
}

#[track_caller]
fn close_from_form(page: &Page) {
    page.get_by_test_id(WINDOW)
        .get_by_role(&Role::named("button", "Cancel"))
        .click();
    expect_gone(page, WINDOW);
}

#[track_caller]
fn close_window(page: &Page) {
    page.get_by_test_id(WINDOW)
        .get_by_test_id("task-detail-close")
        .click();
    expect_gone(page, WINDOW);
}

fn todo_opens_on_form() {
    set_timeout(45_000);
    let page = open_board_with(&todo_artifact(), &todo_view_left_open(), &[], &[]);
    click_card(&page, TODO);
    expect_on_form(&page);
    close_from_form(&page);

    open_todo_from_elsewhere(&page);
    expect_on_form(&page);

    // The chip of the card while the window is open. The window lies over the card, and a click beside it would close it, so these
    // are the two calls that the chip makes.
    page.evaluate_with(
        "(task) => {
          const session = window.__zustandStores.session.getState();
          if (!session.artifactsOpenTasks.has(task)) session.toggleArtifactsOpen(task);
          session.setDetailTaskId(task, { artifactsView: true });
        }",
        TODO,
    );
    expect_shown(&page, VIEW);
    expect_inert(&page, FORM);

    // The chip asked for the view once, and the next time the form comes again.
    close_window(&page);
    open_todo_from_elsewhere(&page);
    expect_on_form(&page);

    // The saved view says open while the form is in front. Still one press is enough.
    click(&page, TOGGLE);
    expect_shown(&page, VIEW);
    expect_inert(&page, FORM);
    close_window(&page);

    card(&page, TODO)
        .get_by_test_id("task-card-artifacts")
        .click();
    expect_shown(&page, VIEW);
    expect_inert(&page, FORM);
    click(&page, TOGGLE);
    expect_on_form(&page);
    // Cancel closes the window, because behind the form of this task there is nothing.
    close_from_form(&page);
}

/// The core asks for no window on a task in To Do. One that was moved there just then can still get the call.
fn first_save_leaves_form() {
    set_timeout(45_000);
    let page = open_board(&json!({}));
    click_card(&page, TODO);
    expect_shown(&page, FORM);

    let mut artifact = release_notes();
    artifact["taskId"] = json!(TODO);
    artifact["id"] = json!("art-todo-first");
    agent_saves(&page, &artifact, true);
    // It has done something: the view counts as open.
    let is_open = || {
        page.evaluate_with(
            "(task) => window.__zustandStores.session.getState().artifactsOpenTasks.has(task)",
            TODO,
        )
    };
    poll(is_open).timeout(10_000).to_be(true);

    expect_usable(&page, FORM);
    expect_gone(&page, VIEW);
    expect(&page.get_by_test_id(TOGGLE))
        .to_have_accessible_description(pattern("^Show artifacts", ""));
}

fn escape_on_nothing() {
    set_timeout(30_000);
    let page = open_task(&json!({}), &[]);
    let press_on_nothing = || {
        let_go_of_keyboard(&page);
        page.press("Escape");
    };
    click(&page, TOGGLE);
    expect_shown(&page, EMPTY);
    press_on_nothing();
    // If Escape had closed the view, this press would open it.
    click(&page, TOGGLE);
    expect_gone(&page, VIEW);
    expect_shown(&page, WINDOW);
    press_on_nothing();
    expect_gone(&page, WINDOW);
}

/// The keys that show and hide the view.
const TOGGLE_KEYS: &str = "Control+Shift+O";

fn way_back_to_agent() {
    set_timeout(45_000);
    let page = open_task(&one(), &[]);
    let agent = page.get_by_test_id(AGENT);
    // The view says that it slides only while it does, and a look can come too late for that. So each word of it is kept.
    page.evaluate(
        r#"() => {
          const seen = [];
          window.__motionSeen = seen;
          new MutationObserver(() => {
            const motion = document.querySelector('[data-testid="artifacts-view"]')?.getAttribute('data-motion');
            if (motion && seen.at(-1) !== motion) seen.push(motion);
          }).observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ['data-motion'] });
        }"#,
    );
    let motion_seen = || -> Vec<String> { page.read("() => window.__motionSeen", ()) };

    click_at(&page, WINDOW, 20.0, 10.0);
    page.press(TOGGLE_KEYS);
    expect_shown(&page, VIEW);
    poll(motion_seen).until(|seen| seen.iter().any(|motion| motion == "enter"));
    expect_view_stands(&page);
    expect(&agent).to_be_visible();
    expect(&agent).to_have_text("Agent");
    // Its mark follows the agent of the task.
    expect(&agent).to_have_attribute("data-agent-state", pattern("working|needs-you|idle", ""));
    expect(&agent).to_have_accessible_description(pattern("Working|Needs you|Idle", ""));

    // On an artifact it is the first in the corner.
    page.get_by_test_id(CARD).first().click();
    stub_viewer(&page);
    set_designer(&page, &designer());
    expect_shown(&page, PUBLISH);
    let order: Vec<f64> = page.read(
        r#"(ids) => ids.map((id) => (
          document.querySelector(`[data-testid="${id}"]`)?.getBoundingClientRect().left ?? -1
        ))"#,
        [AGENT, SHOW_TIMELINE, PUBLISH],
    );
    assert!(order.iter().all(|left| *left >= 0.0), "{order:?}");
    assert!(order[0] < order[1], "{order:?}");
    assert!(order[1] < order[2], "{order:?}");

    // Play turns a lit tool off.
    click(&page, SELECT);
    expect_pressed(&page, SELECT, true);
    push(&page, &json!({ "type": "live", "board": 0 }));
    expect_pressed(&page, SELECT, false);
    expect_pressed(&page, DRAW, false);

    // The canvas passes the keys on, and the view slides away.
    push(&page, &json!({ "type": "toggleView" }));
    poll(motion_seen).until(|seen| seen.iter().any(|motion| motion == "exit"));
    expect_gone(&page, VIEW);
    expect_usable(&page, BODY);

    click(&page, TOGGLE);
    expect(&agent).to_be_visible();
    agent.click();
    expect_gone(&page, VIEW);
}

fn saved_view_opens_flat() {
    set_timeout(30_000);
    let mut todo = todo_view_left_open();
    todo["swimlane_id"] = json!("lane-planning");
    let page = open_board_with(&todo_artifact(), &todo, &[], &[]);
    click_card(&page, TODO);
    expect_shown(&page, VIEW);
    expect_view_stands(&page);
}

fn press_during_slide() {
    set_timeout(45_000);
    let page = open_task(&one(), &[]);
    click_at(&page, WINDOW, 20.0, 10.0);
    page.press(TOGGLE_KEYS);
    expect_shown(&page, VIEW);
    expect_view_stands(&page);

    // The slide stands still, so that the second press comes in time. A view that never hears of its end closes after 400 ms.
    add_style(
        &page,
        ".artifacts-view-out { animation-play-state: paused !important; }",
    );
    page.press(TOGGLE_KEYS);
    expect_attribute(&page, VIEW, "data-motion", "exit");
    page.press(TOGGLE_KEYS);
    expect_view_stands(&page);
    // It must not close, so this looks at each frame for longer than those 400 ms.
    let stayed = page.evaluate(
        r#"() => new Promise((resolve) => {
          const node = document.querySelector('[data-testid="artifacts-view"]');
          const startedAt = performance.now();
          const look = () => {
            if (!node?.isConnected) resolve(false);
            else if (performance.now() - startedAt > 900) resolve(true);
            else requestAnimationFrame(look);
          };
          look();
        })"#,
    );
    assert_eq!(stayed, true, "the view closed all the same");
    expect_shown(&page, VIEW);

    add_style(&page, ".artifacts-view-out { animation: none !important; }");
    page.press(TOGGLE_KEYS);
    expect_attribute(&page, VIEW, "data-motion", "exit");
    expect(&page.get_by_test_id(VIEW))
        .timeout(3_000)
        .to_have_count(0);
}

/// One session has one terminal on the page. So the window's own goes only where the bar of the view can show the same session.
fn terminal_under_the_view() {
    set_timeout(45_000);
    let page = open_task(&one(), &[]);
    let terminal = page.locator(r#"[data-testid="task-detail-terminal-dim"] .xterm"#);
    expect(&terminal).timeout(10_000).to_have_count(1);

    click(&page, TOGGLE);
    expect_shown(&page, VIEW);
    expect(&terminal).to_have_count(0);

    // With a Design agent the bar is for that one.
    set_designer(&page, &designer());
    expect_shown(&page, VIEW);
    expect(&terminal).timeout(10_000).to_have_count(1);
    expect_inert(&page, BODY);
}

fn close_hands_keyboard_back() {
    set_timeout(45_000);
    let page = open_task(&one(), &[]);
    let input = r#"[data-testid="task-detail-terminal-dim"] .xterm-helper-textarea"#;
    let has_keyboard = || {
        page.evaluate_with(
            "(selector) => document.activeElement?.matches(selector) ?? false",
            input,
        )
    };
    // With a Design agent the terminal of the window stays under the view.
    set_designer(&page, &designer());
    expect(&page.locator(input))
        .timeout(10_000)
        .to_have_count(1);
    click_at(&page, WINDOW, 20.0, 10.0);

    page.press(TOGGLE_KEYS);
    expect_shown(&page, VIEW);
    let_go_of_keyboard(&page);
    assert_eq!(has_keyboard(), false);
    page.press(TOGGLE_KEYS);
    expect_gone(&page, VIEW);
    poll(has_keyboard).to_be(true);

    click(&page, TOGGLE);
    expect_shown(&page, VIEW);
    let_go_of_keyboard(&page);
    click(&page, AGENT);
    expect_gone(&page, VIEW);
    poll(has_keyboard).to_be(true);
}

/// The canvas is a page of its own. A key pressed there does something only when it was told of that key.
fn combos_for_the_canvas() {
    set_timeout(45_000);
    let page = open_task(&one(), &[]);
    click_at(&page, WINDOW, 20.0, 10.0);
    open_canvas(&page);
    let sent = |name: &'static str| {
        page.evaluate_with(
            "(name) => {
              const sent = window.__viewerStub.toolKeys;
              return sent.length === 0 ? 'none sent' : JSON.parse(sent.at(-1))[name] ?? null;
            }",
            name,
        )
    };
    poll(|| sent("toggleView")).to_be("Mod+Shift+O");
    poll(|| sent("zoom")).to_be(json!({ "reset": "3", "width": "4", "view": "5" }));

    // Somebody chooses other keys.
    page.evaluate(
        "() => {
          const chosen = { 'taskDetail.toggleArtifacts': 'Mod+Shift+K', 'artifacts.fitView': '7' };
          window.__zustandStores.config.setState((state) => ({
            globalConfig: { ...state.globalConfig, hotkeyOverrides: { ...state.globalConfig.hotkeyOverrides, ...chosen } },
          }));
        }",
    );
    poll(|| sent("toggleView")).to_be("Mod+Shift+K");
    poll(|| sent("zoom")).to_be(json!({ "reset": "3", "width": "4", "view": "7" }));

    // Another window comes to the front, and the keys are for that one.
    open_todo_from_elsewhere(&page);
    expect_count(&page, WINDOW, 2);
    poll(|| sent("toggleView")).to_be(Value::Null);
    poll(|| sent("zoom")).to_be(json!({}));
}

fn who_opens_with_a_slide() {
    set_timeout(60_000);
    // A user, from under the form.
    let page = open_board_with(&todo_artifact(), &todo_view_left_open(), &[], &[]);
    click_card(&page, TODO);
    expect_shown(&page, FORM);
    expect_gone(&page, VIEW);
    click(&page, TOGGLE);
    expect_attribute(&page, VIEW, "data-motion", "enter");
    expect_view_stands(&page);

    // An agent. A slide is over in 180 ms, so each change of the page is looked at.
    let page = open_task(&json!({}), &[]);
    page.evaluate(
        r#"() => {
          const seen = { mounted: false, motion: false };
          window.__viewMotionSeen = seen;
          new MutationObserver(() => {
            const node = document.querySelector('[data-testid="artifacts-view"]');
            if (!node) return;
            seen.mounted = true;
            if (node.hasAttribute('data-motion') || /artifacts-view-(in|out)/.test(node.className)) seen.motion = true;
          }).observe(document.body, { subtree: true, childList: true, attributes: true });
        }"#,
    );
    agent_saves(&page, &release_notes(), false);
    expect(&page.get_by_test_id(CHIP))
        .timeout(15_000)
        .to_have_text("v1");
    assert_eq!(
        page.evaluate("() => window.__viewMotionSeen"),
        json!({ "mounted": true, "motion": false })
    );
}

fn one_view_at_the_right() {
    set_timeout(45_000);
    let page = open_task(&json!({}), &[]);
    let open = || {
        page.evaluate_with(
            "(task) => {
              const { changesOpenTasks, artifactsOpenTasks } = window.__zustandStores.session.getState();
              return { changes: changesOpenTasks.has(task), artifacts: artifactsOpenTasks.has(task) };
            }",
            TASK,
        )
    };
    let shell = "shell-pane";

    click(&page, "changes-toggle");
    poll(open).to_be(json!({ "changes": true, "artifacts": false }));
    click(&page, TOGGLE);
    expect_shown(&page, VIEW);
    poll(open).to_be(json!({ "changes": false, "artifacts": true }));
    click(&page, "changes-toggle");
    expect_gone(&page, VIEW);
    poll(open).to_be(json!({ "changes": true, "artifacts": false }));

    click(&page, "shell-toggle");
    expect_shown(&page, shell);
    click(&page, TOGGLE);
    expect_shown(&page, VIEW);
    expect_gone(&page, shell);
    click(&page, "shell-toggle");
    expect_gone(&page, VIEW);
    expect_shown(&page, shell);
}

const ON_DONE: &str = "artifacts-on-done-choice";

fn on_done_setting() {
    set_timeout(45_000);
    let page = open_board(&json!({}));
    let choice = page.get_by_test_id(ON_DONE);
    let delete = choice.get_by_role(&Role::named("radio", "Delete"));
    let open_tab = || {
        click(&page, "settings-button");
        click(&page, "settings-tab-artifacts");
        expect(&choice).to_be_visible();
    };
    open_tab();
    expect(&choice.get_by_role(&Role::named("radio", "Keep"))).to_be_checked();
    delete.click();
    expect(&delete).to_be_checked();
    poll(|| {
        page.evaluate("async () => (await window.electronAPI.config.getGlobal()).artifacts?.onDone")
    })
    .to_be("delete");

    // The settings listen for Escape on the document.
    page.evaluate(
        "() => { document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); }",
    );
    expect_gone(&page, "settings-panel");
    open_tab();
    expect(&delete).to_be_checked();
}

fn settings_from_the_core() {
    set_timeout(30_000);
    let page = open_board(&json!({}));
    // The page listens only once it is drawn, so it is asked until it hears.
    poll(|| {
        page.evaluate(
            "() => {
              const ask = window.__mockArtifactsSettingsRequested;
              if (!ask) return false;
              ask();
              const { settingsOpen, lastSettingsTab } = window.__zustandStores.config.getState();
              return settingsOpen && lastSettingsTab === 'artifacts';
            }",
        )
    })
    .to_be(true);
    expect_shown(&page, ON_DONE);
}

fn edit_from_the_original() {
    set_timeout(45_000);
    let source = unsaved("art-source", "Source page", &original("page", None));
    let page = open_task(&of_task(&[source]), &[]);
    click(&page, TOGGLE);
    click(&page, CARD);
    stub_viewer(&page);
    let edit = "artifacts-view-edit";
    expect_shown(&page, edit);
    expect_gone(&page, CHIP);
    // Only what the viewer is asked to show from here on counts.
    page.evaluate("() => { window.__viewerStub.shownAll.length = 0; }");
    let beside = r#""beside""#;

    messages_reach_agent(&page);
    set_activity(&page, SESSION, "thinking");
    click(&page, edit);
    expect_gone(&page, edit);
    expect_attribute(&page, CHIP, "data-building", "true");
    // Until the first save there is nothing to put beside the Original.
    let codes = shown_codes(&page);
    assert!(!codes.iter().any(|code| code.contains(beside)), "{codes:?}");

    page.evaluate(
        "() => {
          const api = window.electronAPI.localArtifacts;
          const readList = api.list.bind(api);
          const saved = { number: 1, savedAt: '2026-12-05T10:00:00.000Z', bytes: 512 };
          api.list = async (...from) => (
            (await readList(...from)).map((artifact) => ({ ...artifact, versions: [saved], nextVersion: 2 }))
          );
        }",
    );
    agent_shows(&page, "art-source", None);
    poll(|| {
        shown_codes(&page)
            .iter()
            .any(|code| code.contains(r#""beside":"original""#))
    })
    .to_be(true);

    // With the end of the turn the new version stands alone.
    let shown_before = shown_codes(&page).len();
    set_activity(&page, SESSION, "idle");
    end_build(&page, "art-source", SESSION);
    expect(&page.get_by_test_id(CHIP))
        .not()
        .to_have_attribute("data-building", "true");
    poll(|| {
        let codes = shown_codes(&page);
        codes.len() > shown_before && !codes.last().is_some_and(|code| code.contains(beside))
    })
    .to_be(true);
}

const NAME_MENU: &str = "artifact-name-menu";

/// The addresses that went to the browser of the computer.
#[track_caller]
fn opened_addresses(page: &Page) -> Vec<String> {
    page.read("() => window.__openedUrls", ())
}

fn name_menu() {
    set_timeout(60_000);
    let long_name =
        "Quarterly plan redesign with every regional tier, each billing cycle and the legacy plans";
    let mut long = release_notes();
    long["id"] = json!("art-long");
    long["name"] = json!(long_name);
    let mut source = unsaved("art-source", "Source page", &original("page", None));
    source["versions"] =
        json!([{ "number": 1, "savedAt": "2026-12-05T10:00:00.000Z", "bytes": 2048 }]);
    source["nextVersion"] = json!(2);
    source["updatedAt"] = json!("2026-12-05T10:00:00.000Z");
    let page = open_task(&of_task(&[pricing(), long, source]), &[]);
    click(&page, TOGGLE);
    let cards = page.get_by_test_id(CARD);
    let name = page.get_by_test_id(NAME);
    page.evaluate(
        "() => {
          window.__openedUrls = [];
          window.electronAPI.shell.openExternal = async (url) => { window.__openedUrls.push(url); };
        }",
    );
    cards.having_text("Pricing page").click();

    // Only a name that is cut off has a tip, with the whole of it.
    expect(&name).to_contain_text("Pricing page");
    expect(&name).to_have_accessible_description("");
    click(&page, BACK);
    page.set_viewport_size(964, 700);
    cards.having_text("Quarterly plan").click();
    expect(&name).to_have_accessible_description(long_name);
    page.set_viewport_size(1600, 1000);
    click(&page, BACK);
    cards.having_text("Pricing page").click();
    expect(&name).to_have_accessible_description("");

    // The browser gets the version on screen. With Control a click on the name does it without the menu.
    name.click();
    expect_shown(&page, NAME_MENU);
    click(&page, "artifact-open-in-browser");
    expect_gone(&page, NAME_MENU);
    poll(|| opened_addresses(&page).len()).to_be(1);
    let first = opened_addresses(&page).swap_remove(0);
    assert!(first.contains("v=3"), "{first}");
    page.key_down("ControlOrMeta");
    name.click();
    page.key_up("ControlOrMeta");
    poll(|| opened_addresses(&page).len()).to_be(2);
    let second = opened_addresses(&page).swap_remove(1);
    assert!(second.contains("v=3"), "{second}");
    expect_gone(&page, NAME_MENU);

    menu_closes_alone(&page, NAME, NAME_MENU);
    menu_closes_alone(&page, CHIP, VERSIONS);

    // The question has the keyboard on Delete, and a cancel ends on the menu again.
    name.click();
    click(&page, "artifact-delete");
    expect_words(&page, CONFIRM, "Delete Pricing page?");
    expect_words(&page, CONFIRM, "Removes every version (");
    expect(&page.get_by_test_id(CONFIRM))
        .not()
        .to_contain_text("original");
    expect(&page.get_by_test_id(CONFIRM_YES)).to_be_focused();
    expect_shown(&page, NAME_MENU);
    click(&page, CONFIRM_NO);
    expect_gone(&page, CONFIRM);
    expect_shown(&page, NAME_MENU);
    page.press("Escape");
    expect_gone(&page, NAME_MENU);

    // An artifact with an Original says that it goes too.
    click(&page, BACK);
    cards.having_text("Source page").click();
    name.click();
    click(&page, "artifact-delete");
    expect_words(&page, CONFIRM, "Removes the original and every version (");
    click(&page, CONFIRM_NO);
    expect_gone(&page, CONFIRM);
}

/// Escape and a press beside it close a menu, and leave the window of the task.
#[track_caller]
fn menu_closes_alone(page: &Page, button: &str, menu: &str) {
    click(page, button);
    expect_shown(page, menu);
    page.press("Escape");
    expect_gone(page, menu);
    expect_shown(page, WINDOW);
    click(page, button);
    expect_shown(page, menu);
    click_at(page, VIEW, 600.0, 300.0);
    expect_gone(page, menu);
    expect_shown(page, WINDOW);
}
