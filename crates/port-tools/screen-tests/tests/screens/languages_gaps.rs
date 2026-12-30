//! A session in German at the smallest window. Without this, English words stand in the middle of a translated screen, a longer word
//! pushes a button out to a side, or a name that a person typed is changed.
use crate::app::{WINDOW_FLOOR, fill, open_app};
use crate::expect::expect;
use crate::locator::{Find, Role, pattern};
use crate::page::{Open, Page};
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[(
    "a German session at the smallest window keeps its dialog buttons inside the sides of the window, translates the default priority names and leaves typed names alone",
    german_session,
)]);

/// The name of the project. The app has a translation for these words.
const NAME: &str = "Delete task";

fn german_session() {
    set_timeout(45_000);
    let how = Open {
        size: Some(WINDOW_FLOOR),
        ..Open::default()
    };
    let seed = fill(include_str!("seeds/languages_gaps.js"), &[("NAME", NAME)]);
    let page = open_app(&how, &[&seed]);
    page.wait_for_selector("text=Kangentic", 15_000);
    priority_names(&page);
    new_task_dialog(&page);
    delete_question(&page);
}

#[track_caller]
fn priority_names(page: &Page) {
    let pill = |task: &str| {
        page.locator(&format!(
            r#"[data-task-id="{task}"] [data-testid="priority-pill"]"#
        ))
    };
    expect(&pill("task-default")).to_have_accessible_name(pattern("Dringend", ""));
    expect(&pill("task-default"))
        .not()
        .to_have_accessible_name(pattern("Urgent", ""));
    expect(&pill("task-typed")).to_have_accessible_name(pattern("Cancel", ""));
}

/// The dialog for a new task, and the question before it is thrown away.
#[track_caller]
fn new_task_dialog(page: &Page) {
    let to_do = page.locator(r#"[data-swimlane-name="To Do"]"#);
    expect(&to_do).not().to_contain_text("Add task");
    to_do.get_by_text("Aufgabe hinzuf\u{fc}gen").click();
    let dialog = page.get_by_test_id("new-task-dialog");
    expect(&dialog).to_contain_text("Neue Aufgabe");
    // In 0.74.0 the form is a little higher than this window, so its buttons show only in part. A longer word can push them out to a
    // side, which is what is asked here.
    let cancel = dialog.get_by_role(&Role::named("button", "Abbrechen"));
    let create = dialog.get_by_role(&Role::named("button", "Erstellen"));
    for button in [&create, &cancel] {
        expect(button).to_be_in_viewport_by(0.4);
        let place = button.bounding_box();
        assert!(place.x >= 0.0, "a button is at {place:?}");
        assert!(
            place.right() <= f64::from(WINDOW_FLOOR.0),
            "a button is at {place:?}"
        );
    }
    dialog
        .get_by_test_id("task-description")
        .fill("Not saved yet");
    cancel.click();
    expect(&page.get_by_text("Nicht gespeicherte \u{c4}nderungen verwerfen?")).to_be_visible();
    let discard = page.get_by_role(&Role::named("button", "Verwerfen"));
    expect(&discard).to_be_in_viewport_by(1.0);
    discard.click();
    expect(&dialog).to_have_count(0);
}

/// The name of a project inside a translated sentence.
#[track_caller]
fn delete_question(page: &Page) {
    page.get_by_test_id("sidebar-area")
        .get_by_text_exactly(NAME)
        .right_click();
    page.get_by_text_exactly("L\u{f6}schen").click();
    let question = format!("M\u{f6}chten Sie \u{201e}{NAME}\u{201c} wirklich l\u{f6}schen?");
    expect(&page.get_by_text(question)).to_be_visible();
}
