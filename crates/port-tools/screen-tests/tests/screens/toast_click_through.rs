//! A notice lies in the corner where a dialog has its Save and Cancel. Without these it could take the clicks that are meant for them, or
//! its own buttons could take none, and a save that failed could be told as one that worked.
use serde_json::{Value, json};

use crate::app::{WINDOW, create_project, launch_page, open_app, settle_frames};
use crate::expect::{expect, poll};
use crate::locator::{Area, Find, Locator};
use crate::page::{Open, Page};
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "a toast does not eat clicks on what is under it > the card falls through while the dismiss button stays hit-testable",
        only_the_button_takes_clicks,
    ),
    (
        "a toast does not eat clicks on what is under it > the dismiss button still dismisses through a real click",
        dismissed_by_a_click,
    ),
    (
        "a toast does not eat clicks on what is under it > a toast still leaves the store when transitionend never fires",
        goes_without_the_end_of_its_motion,
    ),
    (
        "a toast does not eat clicks on what is under it > an error toast copies its title and message, and other variants carry no copy button",
        copies_an_error,
    ),
    (
        "a toast does not eat clicks on what is under it > the action button opts back in to pointer events and its onClick still fires",
        action_button,
    ),
    (
        "a toast does not eat clicks on what is under it > a rejected clipboard write leaves the copy button unflipped",
        copy_that_failed,
    ),
    (
        "a toast does not eat clicks on what is under it > the copy button reverts to Copy message after COPY_FEEDBACK_MS",
        copy_button_goes_back,
    ),
    (
        "a toast does not eat clicks on what is under it > Save lands when a toast covers it",
        save_under_a_toast,
    ),
    (
        "a toast does not eat clicks on what is under it > Cancel lands when a toast covers it",
        cancel_under_a_toast,
    ),
    (
        "a toast does not eat clicks on what is under it > a failed profile save keeps the dialog open and prints no success",
        profiles_that_were_not_saved,
    ),
]);

/// What the app writes over a failed write of its settings.
const TITLE: &str = "Change not saved to disk";
const SHORT: &str = "Kangentic could not save a change to disk.";
/// So long that its card is several lines high and reaches the buttons of the Column Manager.
const TALL: &str = "Kangentic could not save a change to disk because the file is in use or read-only, so the column layout, the board \
                    profiles and the per-project settings you just changed may be lost when Kangentic restarts. Close the program \
                    holding the file.";

/// The app in a page that may read the clipboard.
#[track_caller]
fn launch_with_clipboard() -> Page {
    let how = Open {
        size: Some(WINDOW),
        permissions: &["clipboard-read", "clipboard-write"],
        ..Open::default()
    };
    let page = open_app(&how, &[]);
    page.wait_for_selector("text=Kangentic", 15_000);
    page
}

fn toasts(page: &Page) -> Locator {
    page.get_by_test_id("toast")
}

/// The mock can tell of a failed write once the page listens.
#[track_caller]
fn wait_until_it_listens(page: &Page) {
    poll(|| page.evaluate("() => typeof window.__mockFireConfigWriteFailed === 'function'"))
        .to_be(true);
}

/// Tells of a failed write. The app shows it for 12 seconds.
#[track_caller]
fn push(page: &Page, message: &str) {
    let before = toasts(page).count();
    page.evaluate_with(
        "(text) => { window.__mockFireConfigWriteFailed(text); }",
        message,
    );
    expect(&toasts(page)).to_have_count(before + 1);
}

#[track_caller]
fn raise(page: &Page, toast: &Value) {
    page.evaluate_with(
        "(toast) => { window.__zustandStores.toast.getState().addToast(toast); }",
        toast,
    );
}

/// Whether a click in the middle of this part lands in the holder around it. A box says nothing about what lies on top.
#[track_caller]
fn click_stays_in(part: &Locator, holder: &str) -> bool {
    let stays = part.evaluate_with(
        "(element, holder) => {
          const box = element.getBoundingClientRect();
          const hit = document.elementFromPoint(Math.round(box.left + box.width / 2), Math.round(box.top + box.height / 2));
          if (!hit) throw new Error('the part is outside of the window');
          return element.closest(holder).contains(hit);
        }",
        holder,
    );
    stays == true
}

/// Raises notices until they lie over the target, and gives its middle. If none does, a click on it would show nothing.
#[track_caller]
fn cover_with_toasts(page: &Page, target: &Locator) -> (f64, f64) {
    let area = target.bounding_box();
    let covers = |card: &Area| {
        card.x < area.right()
            && card.right() > area.x
            && card.y < area.bottom()
            && card.bottom() > area.y
    };
    // The app shows five at most.
    for _ in 0..5 {
        push(page, TALL);
        let cards = toasts(page);
        if (0..cards.count()).any(|place| covers(&cards.nth(place).bounding_box())) {
            let (x, y) = area.middle();
            return (x.round(), y.round());
        }
    }
    panic!("no toast came to lie over {}", target.selector());
}

fn only_the_button_takes_clicks() {
    let page = launch_page();
    wait_until_it_listens(&page);
    push(&page, SHORT);
    let card = r#"[data-testid="toast"]"#;
    assert!(
        !click_stays_in(&page.get_by_test_id("toast-body"), card),
        "the message took the click"
    );
    assert!(
        !click_stays_in(&page.get_by_test_id("toast-countdown"), card),
        "the line that runs down took the click"
    );
    assert!(
        click_stays_in(&page.get_by_test_id("toast-dismiss"), "button"),
        "nobody can click on the X"
    );
}

fn dismissed_by_a_click() {
    let page = launch_page();
    wait_until_it_listens(&page);
    push(&page, SHORT);
    page.get_by_test_id("toast-dismiss").click();
    // By itself it would stay for longer than this waits.
    expect(&toasts(&page)).that_stays().to_have_count(0);
}

fn goes_without_the_end_of_its_motion() {
    let page = launch_page();
    wait_until_it_listens(&page);
    push(&page, SHORT);
    // A window that nobody sees draws nothing, and then the browser never says that the motion has ended.
    page.evaluate(
        "() => { document.addEventListener('transitionend', (event) => event.stopPropagation(), true); }",
    );
    page.get_by_test_id("toast-dismiss").click();
    expect(&toasts(&page)).that_stays().to_have_count(0);
}

fn copies_an_error() {
    let page = launch_with_clipboard();
    wait_until_it_listens(&page);
    push(&page, SHORT);
    let copy = page.get_by_test_id("toast-copy");
    expect(&copy).to_have_count(1);
    copy.click();
    // Windows gives the end of a line back as two letters.
    let copied = || {
        page.evaluate(r"async () => (await navigator.clipboard.readText()).replace(/\r\n/g, '\n')")
    };
    poll(copied).to_be(format!("{TITLE}\n{SHORT}"));
    expect(&copy).to_have_attribute("aria-label", "Message copied");

    raise(
        &page,
        &json!({ "title": "Board saved", "message": "Saved 1 column.", "variant": "info" }),
    );
    expect(&toasts(&page)).to_have_count(2);
    expect(&copy).to_have_count(1);
}

fn action_button() {
    let page = launch_page();
    page.evaluate(
        "() => {
          window.__zustandStores.toast.getState().addToast({
            title: 'Action needed', message: 'A background task needs your attention', variant: 'info', persistent: true,
            action: { label: 'Retry', onClick: () => { window.__toastActionClicked = true; } },
          });
        }",
    );
    expect(&toasts(&page)).to_have_count(1);
    let action = toasts(&page).locator("button").having_text("Retry");
    assert!(
        click_stays_in(&action, "button"),
        "nobody can click on the button"
    );
    action.click();
    poll(|| page.evaluate("() => window.__toastActionClicked ?? false"))
        .timeout(2_000)
        .to_be(true);
}

fn copy_that_failed() {
    let page = launch_page();
    wait_until_it_listens(&page);
    push(&page, SHORT);
    // It counts, so that a click that went elsewhere does not look like a failed copy.
    page.evaluate(
        "() => {
          window.__refusedCopies = 0;
          navigator.clipboard.writeText = () => {
            window.__refusedCopies += 1;
            return Promise.reject(new Error('clipboard write denied'));
          };
        }",
    );
    let copy = page.get_by_test_id("toast-copy");
    copy.click();
    poll(|| page.evaluate("() => window.__refusedCopies"))
        .timeout(2_000)
        .to_be(1);

    // Read once. A wrong label goes back by itself after a moment, and a claim that waits would not see it.
    settle_frames(&page, 2);
    let label = copy.get_attribute("aria-label");
    assert_eq!(label.as_deref(), Some("Copy message"));
}

fn copy_button_goes_back() {
    let page = launch_with_clipboard();
    // It has to stay for longer than its button needs to go back.
    raise(
        &page,
        &json!({ "title": TITLE, "message": SHORT, "variant": "error", "durationMs": 60_000 }),
    );
    expect(&toasts(&page)).to_have_count(1);
    let copy = page.get_by_test_id("toast-copy");
    copy.click();
    expect(&copy).to_have_attribute("aria-label", "Message copied");
    expect(&copy).to_have_attribute("aria-label", "Copy message");
}

fn dialog(page: &Page) -> Locator {
    page.get_by_test_id("board-manager-dialog")
}

/// The Column Manager, opened by a click on the name of a column.
#[track_caller]
fn open_column_manager(page: &Page) {
    page.locator(r#"[data-swimlane-name="Planning"]"#)
        .locator("text=Planning")
        .click();
    expect(&dialog(page)).to_be_visible();
}

/// The Column Manager with another name for Planning. Without a change Save does nothing and Cancel asks nothing.
#[track_caller]
fn open_with_new_name(project: &str, name: &str) -> Page {
    let page = launch_page();
    create_project(&page, project);
    wait_until_it_listens(&page);
    open_column_manager(&page);
    page.get_by_test_id("board-manager-name").fill(name);
    expect(&page.get_by_test_id("board-manager-save")).to_be_enabled();
    page
}

fn save_under_a_toast() {
    set_timeout(45_000);
    let renamed = "Planning Through A Toast";
    let page = open_with_new_name("Toast Save", renamed);
    let (x, y) = cover_with_toasts(&page, &page.get_by_test_id("board-manager-save"));
    page.mouse_click(x, y);

    expect(&dialog(&page)).timeout(10_000).to_have_count(0);
    let names: Vec<String> = page.read(
        "async () => (await window.electronAPI.swimlanes.list()).map((lane) => lane.name)",
        (),
    );
    assert!(names.iter().any(|name| name == renamed), "{names:?}");
}

fn cancel_under_a_toast() {
    set_timeout(45_000);
    let page = open_with_new_name("Toast Cancel", "Planning Renamed");
    let (x, y) = cover_with_toasts(&page, &page.get_by_test_id("board-manager-cancel"));
    page.mouse_click(x, y);

    expect(&page.locator("text=Discard unsaved changes?"))
        .timeout(10_000)
        .to_be_visible();
    expect(&dialog(&page)).to_be_visible();
}

fn profiles_that_were_not_saved() {
    set_timeout(45_000);
    let page = launch_page();
    page.evaluate("() => { window.__mockBoardProfilesSaveError = 'kangentic.json is read-only'; }");
    create_project(&page, "Toast Profiles");
    open_column_manager(&page);

    // A new profile is the shortest way to one that has to be saved.
    let name = page.get_by_test_id("profile-name-input");
    page.get_by_test_id("board-manager-profile-new").click();
    name.fill("Review Heavy");
    page.get_by_test_id("profile-name-confirm").click();
    expect(&name).to_have_count(0);
    let save = page.get_by_test_id("board-manager-save");
    expect(&save).to_be_enabled();
    save.click();

    // Both notices would come at once, so one look that has the failure would have the success too. A second look could come after it went.
    let texts = poll(|| toasts(&page).all_text_contents()).until(|texts| {
        texts
            .iter()
            .any(|text| text.to_lowercase().contains("couldn't save profiles"))
    });
    let is_success = |text: &String| {
        let text = text.to_lowercase();
        text.contains("board saved") || text.contains("saved profiles")
    };
    assert!(!texts.iter().any(is_success), "{texts:?}");
    expect(&dialog(&page)).to_be_visible();
    expect(&save).to_be_enabled();
}
