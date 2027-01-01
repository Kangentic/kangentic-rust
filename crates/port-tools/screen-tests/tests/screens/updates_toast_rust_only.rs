//! The toast of an update restarts from its button, which the desktop app does since 0.74.0. Without this a user presses it and nothing
//! happens, loses the toast of a version that is never told of again, or sees a page that they did not ask for.
use serde_json::{Value, json};

use super::updates_page::{calls, ready, say, settle, update_toast, updates_page};
use crate::app::launch_page;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::Page;
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[(
    "Restart to update on the toast restarts from there, and opens the page only to show a wait",
    restarts,
)]);

/// What the core answers from now on. An error makes the question fail. The stand-in core is that of 0.74.0, which answers nothing.
#[track_caller]
fn answers(page: &Page, answer: &str, error: Option<&str>) {
    page.evaluate_with(
        "([answer, error]) => {
          window.electronAPI.updater.installUpdate = async () => {
            (window.__mockInstallUpdateCalls ??= []).push(true);
            if (error !== null) throw new Error(error);
            return answer;
          };
        }",
        json!([answer, error]),
    );
}

/// Presses it, and waits until the page has done what the answer asks of it.
#[track_caller]
fn press(page: &Page, restart: &Locator) {
    let before = calls(page, "__mockInstallUpdateCalls");
    restart.click();
    poll(|| calls(page, "__mockInstallUpdateCalls")).to_be(before + 1);
    settle(page);
}

fn restarts() {
    set_timeout(60_000);
    let page = launch_page();
    let toast = update_toast(&page);
    let restart = toast.get_by_test_id("toast-action");
    let updates = updates_page(&page);
    let with = |version: &str, more: Value| {
        let mut status = ready(version);
        for (name, value) in more.as_object().into_iter().flatten() {
            status[name] = value.clone();
        }
        status
    };

    // No agent works.
    answers(&page, "restarting", None);
    say(&page, &ready("0.2.0"));
    expect(&restart).to_have_text("Restart to update");
    press(&page, &restart);
    expect(&toast).that_stays().to_have_count(0);
    expect(&updates).to_have_count(0);

    // Agents work, so the page shows the wait. After Cancel the toast does not come back.
    answers(&page, "waiting", None);
    say(&page, &ready("0.2.1"));
    press(&page, &restart);
    expect(&updates).to_be_visible();
    let waits = json!({ "phase": "waiting", "waitingAgentCount": 1 });
    say(&page, &with("0.2.1", waits));
    page.get_by_test_id("updates-cancel-restart").click();
    say(&page, &ready("0.2.1"));
    expect(&page.get_by_test_id("updates-restart")).to_be_visible();
    page.press("Escape");
    expect(&updates).to_have_count(0);
    settle(&page);
    expect(&toast).that_stays().to_have_count(0);

    // The question fails.
    answers(&page, "restarting", Some("No handler registered"));
    say(&page, &ready("0.2.2"));
    let body = toast.get_by_test_id("toast-body");
    expect(&body).to_have_text("Version 0.2.2 is ready to install.");
    assert_eq!(restart.locator("svg.lucide-lock").count(), 0);
    press(&page, &restart);
    expect(&toast).to_be_visible();
    expect(&updates).to_have_count(0);

    // Whoever cancels the password keeps the app open, and this version is not told of again.
    answers(&page, "restarting", None);
    say(&page, &with("0.2.3", json!({ "passwordRequired": true })));
    expect(&body).to_have_text("Version 0.2.3 is ready to install.");
    expect(&restart).to_have_accessible_description("Asks for your password");
    expect(&restart.locator("svg.lucide-lock")).to_have_count(1);
    press(&page, &restart);
    expect(&toast).to_be_visible();
    expect(&updates).to_have_count(0);

    let blocked = json!({ "message": "Free up disk space to install this update." });
    say(
        &page,
        &with("0.2.3", json!({ "phase": "blocked", "blocked": blocked })),
    );
    expect(&toast).that_stays().to_have_count(0);
    expect(&updates).to_have_count(0);

    // A click beside the button opens the page.
    say(&page, &ready("0.2.4"));
    body.click();
    expect(&updates).to_be_visible();
    expect(&toast).that_stays().to_have_count(0);
}
