//! Without this a look at another project loads the page of an open Browser pane anew, and its task comes back on a form that nobody
//! opened there.
use serde_json::{Value, json};

use crate::browser_pane::{GUEST, PROJECT, TASK, attach_guest, calls, card, open, pane, toggle};
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[(
    "useBrowserUrl refetch guard (retained-pane project switch) > a resolved pane survives the outgoing-project switch race: same guest, no reload",
    switch_and_back,
)]);

/// Goes to a project by its row.
#[track_caller]
fn switch_to(page: &Page, name: &str) {
    page.locator(&format!(r#"[role="button"]:has-text("{name}")"#))
        .click();
}

/// The project that the task's window is kept for while another one is open, or null.
#[track_caller]
fn kept_for(page: &Page) -> Value {
    page.evaluate_with(
        "(task) => {
          const windows = Object.values(window.__zustandStores.window.getState().windows);
          return windows.find((one) => one.anchor === task)?.retainedProjectId ?? null;
        }",
        TASK,
    )
}

/// The project and the guest that the core was told last.
#[track_caller]
fn last_told(page: &Page) -> Value {
    page.evaluate(
        "() => {
          const last = window.__mockBrowser.getPaneCalls().filter((call) => call.type === 'register').at(-1);
          return last ? { projectId: last.input.projectId, webContentsId: last.input.webContentsId } : null;
        }",
    )
}

fn switch_and_back() {
    let page = open(&[include_str!("seeds/browser_pane_refetch_guard.js")]);
    card(&page).click();
    page.get_by_test_id("task-detail-dialog")
        .wait_visible(5_000);
    toggle(&page).click();
    pane(&page).wait_visible(5_000);
    attach_guest(&page);
    poll(|| calls(&page, "register") > 0).to_be(true);

    switch_to(&page, "Pane Elsewhere");
    poll(|| kept_for(&page)).to_be(PROJECT);

    // For a moment the pane belongs to the other project, and asks for an address there. It may tell the core so. But if it waits for
    // that address, it goes away, and its next guest has no number. Then the other project is the last that the core heard of.
    poll(|| last_told(&page)).to_be(json!({ "projectId": PROJECT, "webContentsId": GUEST }));

    // The Agent Monitor asks for the edit form of a task by this, and has a window of its own for it.
    page.evaluate_with(
        "(task) => { window.__zustandStores.session.getState().requestTaskEdit(task); }",
        TASK,
    );
    switch_to(&page, "Pane Origin");
    poll(|| kept_for(&page)).to_be(Value::Null);

    // The window is back with its terminal and its pane, so a missing form is no missing window.
    let body = page.get_by_test_id("task-detail-body-slot");
    expect(&body).to_have_count(1);
    expect(&body).not().to_have_attribute("inert", "");
    expect(&page.get_by_test_id("task-detail-edit-scroll")).to_have_count(0);
}
