//! A task that moves into a window of its own takes along what its Artifacts view showed. Without this the user loses the place in a
//! review, or finds the view open over a terminal or a form.
use serde_json::{Value, json};

use crate::app::{fill, open_app};
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::page::{Open, Page};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Popping a task out of its Artifacts view > a view change inside the save debounce is on the task before the window is asked for",
        saves_before_it_opens,
    ),
    (
        "Popping a task out of its Artifacts view > a window opened with no artifact in its params opens on the place the task last saved",
        opens_on_the_saved_place,
    ),
    (
        "Popping a task out of its Artifacts view > a task popped out from its terminal opens on the terminal, with the Artifacts view closed, though its saved view names an artifact",
        opens_on_the_terminal,
    ),
    (
        "Popping a task out of its Artifacts view > a To Do task popped out from its edit form opens on the form, with the Artifacts view closed, though its saved view names an artifact",
        opens_on_the_form,
    ),
]);

/// Makes the page the window of the task, with nothing said about an artifact.
const IN_ITS_WINDOW: &str = include_str!("seeds/artifacts_pop_out_saved_view_window.js");

/// The app with a task that has two artifacts. `patch` is what differs in the task.
#[track_caller]
fn open(patch: &Value, script: &str) -> Page {
    let how = Open {
        size: Some((1600, 1000)),
        ..Open::default()
    };
    let seed = fill(
        include_str!("seeds/artifacts_pop_out_saved_view.js"),
        &[("TASK_PATCH", &patch.to_string())],
    );
    open_app(&how, &[&seed, script])
}

/// Stands in for the page inside the viewer, which the mock has not. It answers the commands, and gives an event to whoever waits
/// for the next one.
#[track_caller]
fn stub_viewer(page: &Page) {
    page.get_by_test_id("artifact-viewer-webview")
        .wait_attached(15_000);
    page.evaluate(
        r#"() => {
          const element = document.querySelector('[data-testid="artifact-viewer-webview"]');
          const queued = [];
          let waiter = null;
          window.__pushViewerEvent = (event) => {
            if (waiter) {
              const resolve = waiter;
              waiter = null;
              resolve([event]);
            } else queued.push(event);
          };
          element.getWebContentsId = () => 11;
          element.executeJavaScript = (code) => {
            if (code.includes('.show(')) return Promise.resolve({ ok: true });
            if (!code.includes('.next()')) return Promise.resolve(undefined);
            return new Promise((resolve) => {
              if (queued.length > 0) resolve(queued.splice(0));
              else waiter = resolve;
            });
          };
          element.dispatchEvent(new Event('dom-ready'));
        }"#,
    );
}

/// A change of the view is saved half a second later. The new window reads the task at once, so the save has to come first.
fn saves_before_it_opens() {
    let page = open(
        &json!({}),
        include_str!("seeds/artifacts_pop_out_saved_view_order.js"),
    );
    page.wait_for_selector("text=Kangentic", 15_000);
    page.locator(r#"[data-task-id="task-pop"]"#)
        .get_by_text("Pop out task")
        .first()
        .click();
    page.get_by_test_id("task-detail-dialog")
        .wait_visible(5_000);
    page.get_by_test_id("artifacts-view-toggle").click();
    page.get_by_test_id("artifacts-view-card").first().click();
    stub_viewer(&page);
    // The saves of those clicks go out first, so that the list then has only what the change of the view adds.
    poll(|| page.evaluate("() => window.__orderLog.at(-1)")).to_be("save-end");
    page.evaluate(
        "() => {
          window.__orderLog.length = 0;
          window.__savedBlobs.length = 0;
        }",
    );

    page.evaluate("() => { window.__pushViewerEvent({ type: 'view', x: 7, y: 9, zoom: 0.4 }); }");
    let zoom = || {
        page.evaluate(
            "() => window.__zustandStores.session.getState().artifactsPlace['task-pop']?.zoom ?? null",
        )
    };
    poll(zoom).to_be(0.4);
    page.get_by_test_id("pop-out-button-task-detail").click();
    poll(|| page.evaluate("() => window.__orderLog.includes('open')")).to_be(true);
    assert_eq!(
        page.evaluate("() => window.__orderLog"),
        json!(["save-start", "save-end", "open"])
    );
    let saved: String = page.read("() => JSON.stringify(window.__savedBlobs[0])", ());
    assert!(saved.contains(r#""zoom":0.4"#), "it saved {saved}");
}

fn opens_on_the_saved_place() {
    let place = json!({ "artifactId": "art-notes", "x": 21, "y": 43, "zoom": 0.75 });
    let view = json!({
        "artifactsOpen": true, "artifactsSelected": "art-notes", "artifactsPlace": place,
    });
    let page = open(
        &json!({ "detail_view_state": view.to_string() }),
        IN_ITS_WINDOW,
    );
    // These notes have one version and the other artifact has three, so the version tells which one is open.
    expect(&page.get_by_test_id("artifact-version-chip"))
        .timeout(15_000)
        .to_contain_text("v1");
    let state = page.evaluate(
        "() => {
          const state = window.__zustandStores.session.getState();
          return {
            place: state.artifactsPlace['task-pop'],
            selected: state.artifactsSelected['task-pop'],
            open: state.artifactsOpenTasks.has('task-pop'),
          };
        }",
    );
    assert_eq!(
        state,
        json!({ "place": place, "selected": "art-notes", "open": true })
    );
}

/// Its saved view names an artifact and is closed. So the window shows what the task showed, and the Artifacts view stays closed.
#[track_caller]
fn expect_view_closed(patch: &Value, shows: &str) {
    let page = open(patch, IN_ITS_WINDOW);
    let shown = page.get_by_test_id(shows);
    expect(&shown).timeout(15_000).to_be_visible();
    let state = || {
        page.evaluate(
            "() => {
              const state = window.__zustandStores.session.getState();
              return {
                hydrated: state.hydratedDetailViewTasks.has('task-pop'),
                open: state.artifactsOpenTasks.has('task-pop'),
                selected: state.artifactsSelected['task-pop'] ?? null,
                request: state.artifactsViewRequest ?? null,
              };
            }",
        )
    };
    // The saved view was read, and nothing opened it.
    poll(state).to_be(json!({
        "hydrated": true, "open": false, "selected": "art-notes", "request": null,
    }));
    expect(&page.get_by_test_id("artifacts-view")).to_have_count(0);
    expect(&shown).to_be_visible();
}

/// A saved view with an artifact chosen, and not open.
fn closed_view() -> String {
    json!({ "artifactsSelected": "art-notes" }).to_string()
}

fn opens_on_the_terminal() {
    expect_view_closed(
        &json!({ "detail_view_state": closed_view() }),
        "task-detail-dialog",
    );
}

fn opens_on_the_form() {
    expect_view_closed(
        &json!({
            "detail_view_state": closed_view(), "swimlane_id": "lane-to-do", "session_id": null,
        }),
        "task-detail-edit-scroll",
    );
}
