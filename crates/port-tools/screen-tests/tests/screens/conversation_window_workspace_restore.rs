//! The window of a conversation belongs to its project. It goes when another project opens, and comes back where it was, also when its
//! session is gone.
use serde::Deserialize;
use serde_json::{Value, json};

use super::conversation_viewer::conversations::ask_for;
use crate::app::settle_frames;
use crate::counted::present;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, pattern};
use crate::one_agent::{OneAgent, PROJECT, TASK};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "conversation window persistence across a project switch > a conversation window opened live in project A closes on switch-away (no ghost on B), and restores at its saved geometry on switch-back",
        comes_back,
    ),
    (
        "conversation window persistence across a project switch > clearing the conversation signal directly (no project switch) leaves the window open",
        stays_open,
    ),
    (
        "conversation window persistence across a project switch > a restored conversation window whose session no longer exists shows the empty state without dropping its tiled task-detail sibling",
        session_is_gone,
    ),
]);

const OTHER_PROJECT: &str = "project-two";
/// It has a saved layout, with a task beside a conversation.
const SAVED_PROJECT: &str = "project-three";
const SESSION: &str = "session-one";
const GONE_SESSION: &str = "session-gone";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Window {
    id: String,
    /// The session whose conversation it shows.
    anchor: String,
    geometry: Value,
    skip_enter_animation: Option<bool>,
}

#[track_caller]
fn launch() -> Page {
    let window = |anchor: &str, kind: &str, title: &str, x: f64| {
        json!({
            "taskId": anchor,
            "kind": kind,
            "title": title,
            "geometry": { "x": x, "y": 0, "w": 0.5, "h": 1 },
            "restoreGeometry": null,
            "state": "tiled",
        })
    };
    let layout = json!({
        "version": 1,
        "windows": [
            window(TASK, "task-detail", "The one task", 0.0),
            window(GONE_SESSION, "conversation", "Conversation", 0.5),
        ],
        "tileTree": {
            "kind": "split",
            "direction": "horizontal",
            "children": [
                { "kind": "leaf", "taskId": TASK },
                { "kind": "leaf", "taskId": GONE_SESSION },
            ],
            "sizes": [0.5, 0.5],
        },
        "tileTreeRect": { "x": 0, "y": 0, "w": 1, "h": 1 },
        "focusedTaskId": null,
    });
    let config = json!({ "workspaceByProject": { SAVED_PROJECT: layout } });
    OneAgent {
        task: json!({ "agent": null, "projectId": SAVED_PROJECT }),
        without_session: true,
        before: format!("window.__mockConfigOverrides = {config};"),
        after: "window.__mockPreConfigure((state) => {
          for (const id of ['project-two', 'project-three']) {
            state.projects.push({ ...state.projects[0], id, name: id, path: `/mock/${id}` });
          }
        });"
        .to_owned(),
        ..OneAgent::default()
    }
    .launch()
}

/// Opens a project the way a click in the sidebar does.
#[track_caller]
fn open_project(page: &Page, project: &str) {
    page.evaluate_with(
        "async (project) => { await window.__zustandStores.project.getState().openProject(project); }",
        project,
    );
}

fn conversation(page: &Page) -> Locator {
    page.get_by_test_id("conversation-window")
}

#[track_caller]
fn open_conversation(page: &Page) {
    ask_for(page, SESSION, &Value::Null);
    expect(&conversation(page)).to_be_visible();
}

/// What the page knows of the window with the conversation.
#[track_caller]
fn find_window(page: &Page) -> Option<Window> {
    page.read(
        "() => Object.values(window.__zustandStores.window.getState().windows).find((one) => one.kind === 'conversation')",
        (),
    )
}

/// Waits until the page has drawn what it was just asked for, and no animation that ends is left.
#[track_caller]
fn settle(page: &Page) {
    settle_frames(page, 2);
    poll(|| {
        page.read::<usize>(
            "() => document.getAnimations().filter((one) => (
              one.playState === 'running' && one.effect?.getComputedTiming().iterations !== Infinity
            )).length",
            (),
        )
    })
    .to_be(0);
    settle_frames(page, 2);
}

fn comes_back() {
    let page = launch();
    open_conversation(&page);
    let opened = present(find_window(&page), "window of a conversation");
    // No window opens there by itself.
    let place = json!({ "x": 0.22, "y": 0.18, "w": 0.31, "h": 0.42 });
    page.evaluate_with(
        "([id, place]) => { window.__zustandStores.window.getState().setGeometry(id, place); }",
        json!([opened.id, place]),
    );

    open_project(&page, OTHER_PROJECT);
    poll(|| find_window(&page).is_none()).to_be(true);
    expect(&conversation(&page)).to_have_count(0);

    open_project(&page, PROJECT);
    expect(&conversation(&page)).to_be_visible();
    poll(|| find_window(&page).map(|window| window.geometry)).to_be(Some(place));
    let restored = find_window(&page).expect("the window that has just been seen");
    assert_eq!(restored.skip_enter_animation, Some(true));
    assert_eq!(restored.anchor, SESSION);
    // It is there at once, and does not come in once more.
    let frame = page.get_by_test_id(&format!("window-frame-{}", restored.id));
    expect(&frame)
        .not()
        .to_have_class(pattern("overlay-content-in", ""));
}

/// To ask for a conversation opens its window. To ask for none closes nothing.
fn stays_open() {
    let page = launch();
    open_conversation(&page);
    let opened = present(find_window(&page), "window of a conversation");
    page.evaluate(
        "() => { window.__zustandStores.session.getState().setConversationSessionId(null); }",
    );
    // A window that closes plays its animation first.
    settle(&page);
    expect(&conversation(&page)).to_be_visible();
    let still_open = find_window(&page).map(|window| window.id);
    assert_eq!(still_open, Some(opened.id));
}

fn session_is_gone() {
    let page = launch();
    open_project(&page, SAVED_PROJECT);
    expect(&conversation(&page)).timeout(8_000).to_be_visible();
    // The task beside it is there too.
    expect(&page.locator(r#"[data-testid^="window-frame-"]"#))
        .timeout(8_000)
        .to_have_count(2);
    expect(&page.get_by_test_id("conversation-empty"))
        .timeout(8_000)
        .to_be_visible();
    let restored = find_window(&page).expect("the window that has just been seen");
    assert_eq!(restored.anchor, GONE_SESSION);
    assert_eq!(restored.skip_enter_animation, Some(true));
}
