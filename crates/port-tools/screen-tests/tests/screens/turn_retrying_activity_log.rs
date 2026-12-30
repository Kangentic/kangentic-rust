//! The Activity tab of the terminal panel, for an agent whose service is overloaded and that tries again by itself. Without these the
//! user could see no reason for the wait, or take it for a failure that ended the turn.
use crate::expect::expect;
use crate::locator::{Find, Locator, pattern};
use crate::one_agent::OneAgent;
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "ActivityLog - TurnRetrying event rendering > Activity tab button is visible when a running session exists",
        tab_is_there,
    ),
    (
        "ActivityLog - TurnRetrying event rendering > turn_retrying event renders a \"Retrying\" badge in the Activity tab",
        badge,
    ),
    (
        "ActivityLog - TurnRetrying event rendering > turn_retrying event passes its detail text through to the Activity tab row",
        detail,
    ),
    (
        "ActivityLog - TurnRetrying event rendering > the \"Retrying\" badge renders with the warn (amber) variant, not the default variant",
        badge_is_a_warning,
    ),
]);

/// An agent in Planning that works, and whose log has this one event.
#[track_caller]
fn open() -> Page {
    let page = OneAgent {
        lane: Some("Planning"),
        activity: Some("thinking"),
        after: "window.__mockPreConfigure((state) => {
          state.eventCache['session-one'] = [{ ts: Date.now(), type: 'turn_retrying', detail: 'server_error' }];
        });"
        .to_owned(),
        ..OneAgent::default()
    }
    .launch();
    page.locator(r#"[data-swimlane-name="Planning"]"#)
        .wait_visible(15_000);
    page
}

fn activity_tab(page: &Page) -> Locator {
    page.locator(r#"button:has-text("Activity")"#)
}

#[track_caller]
fn open_log() -> Page {
    let page = open();
    activity_tab(&page).click();
    page
}

fn tab_is_there() {
    let page = open();
    expect(&activity_tab(&page)).timeout(10_000).to_be_visible();
}

fn badge() {
    let page = open_log();
    expect(&page.get_by_text_exactly("Retrying")).to_be_visible();
}

fn detail() {
    let page = open_log();
    expect(&page.get_by_text_exactly("server_error")).to_be_visible();
}

fn badge_is_a_warning() {
    let page = open_log();
    let badge = page.get_by_text_exactly("Retrying");
    expect(&badge).to_have_class(pattern("bg-amber-900/30", ""));
    expect(&badge).to_have_class(pattern("text-amber-400", ""));
}
