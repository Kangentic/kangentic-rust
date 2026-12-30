//! How the settings of notices reach what the app does when something happens: Mute holds back toasts and sounds, the core has this
//! window play the sound of a desktop notice, and each desktop notice says which event it is about.
use serde_json::{Value, json};

use crate::app::settle_frames;
use crate::board::toast_count_right_now;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::one_agent::{OneAgent, PROJECT, SESSION, TASK};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Mute reaches the toasts and the sounds > a muted Agent paused toast stays down, and comes back unmuted",
        muted_pause,
    ),
    (
        "Mute reaches the toasts and the sounds > a muted event raises no toast and no sound, and an unmuted one plays its own sound once",
        muted_workflow,
    ),
    (
        "A desktop notice leaves its sound to this window > main's play-sound push starts that event's chosen sound, and a desktop notice carries its event key",
        desktop_notice,
    ),
]);

const TITLE: &str = "Tune the board";

/// Keeps the name of each sound file that the page starts, in place of playing it.
const AUDIO: &str = "
window.__audioCreated = [];
window.Audio = class {
  constructor(source) { window.__audioCreated.push(String(source)); }
  play() { return Promise.resolve(); }
  pause() {}
  addEventListener() {}
  removeEventListener() {}
};";

#[track_caller]
fn launch() -> Page {
    let page = OneAgent {
        task: json!({ "title": TITLE }),
        lane: Some("Code Review"),
        before: AUDIO.to_owned(),
        ..OneAgent::default()
    }
    .launch();
    page.locator(&format!(r#"[data-board-lanes] [data-task-id="{TASK}"]"#))
        .wait_visible(10_000);
    // A toast goes after its time, so it gets a long one.
    change_notices(&page, &json!({}));
    page
}

/// Writes the settings into the store, where the app reads them at each event.
#[track_caller]
fn change_notices(page: &Page, change: &Value) {
    page.evaluate_with(
        "(change) => {
          window.__zustandStores.config.setState(({ config }) => {
            const { muted, sounds, toasts } = config.notifications;
            const notifications = {
              ...config.notifications,
              muted: change.muted ?? muted,
              sounds: { ...sounds, ...change.sounds },
              toasts: { ...toasts, durationSeconds: 60 },
            };
            return { config: { ...config, notifications } };
          });
        }",
        change,
    );
}

/// Has the core tell the page of something, once the page listens for it.
#[track_caller]
fn fire(page: &Page, hook: &str, values: &Value) {
    poll(|| page.evaluate_with("(name) => typeof window[name] === 'function'", hook)).to_be(true);
    page.evaluate_with(
        "([name, values]) => { window[name](...values); }",
        json!([hook, values]),
    );
}

#[track_caller]
fn pause_agent(page: &Page) {
    fire(
        page,
        "__mockFireIdleTimeout",
        &json!([SESSION, TASK, 5, PROJECT]),
    );
}

#[track_caller]
fn complete_workflow(page: &Page) {
    let completed = json!({
        "workflowId": "workflow-notification-events",
        "title": "Ship the release",
        "taskCount": 3,
        "projectId": PROJECT,
    });
    fire(page, "__mockFireWorkflowCompleted", &json!([completed]));
}

/// The name of each sound that was started. A built page has a hash behind it: `chime-Dk3z.wav`.
#[track_caller]
fn started_sounds(page: &Page) -> Value {
    page.evaluate(
        r"() => window.__audioCreated.map((source) => /([a-z]+)(?:-[\w-]+)?\.wav/.exec(source)?.[1] ?? source)",
    )
}

fn toast_title(page: &Page) -> Locator {
    page.get_by_test_id("toast").get_by_test_id("toast-title")
}

fn muted_pause() {
    let page = launch();
    change_notices(&page, &json!({ "muted": true }));
    pause_agent(&page);
    settle_frames(&page, 2);
    assert_eq!(toast_count_right_now(&page, ""), 0);

    // The same again without Mute shows that the page did hear the first one.
    change_notices(&page, &json!({ "muted": false }));
    pause_agent(&page);
    expect(&toast_title(&page)).to_have_text("Agent paused");
}

fn muted_workflow() {
    let page = launch();
    change_notices(
        &page,
        &json!({ "muted": true, "sounds": { "onWorkflowComplete": "chime" } }),
    );
    complete_workflow(&page);
    settle_frames(&page, 2);
    assert_eq!(toast_count_right_now(&page, ""), 0);
    assert_eq!(started_sounds(&page), json!([]));

    change_notices(&page, &json!({ "muted": false }));
    complete_workflow(&page);
    expect(&toast_title(&page)).to_have_text("Workflow complete");
    poll(|| started_sounds(&page)).to_be(json!(["chime"]));
}

fn desktop_notice() {
    let page = launch();
    change_notices(&page, &json!({ "sounds": { "onAgentIdle": "rise" } }));
    fire(&page, "__mockFirePlaySound", &json!(["onAgentIdle"]));
    poll(|| started_sounds(&page)).to_be(json!(["rise"]));

    // Nobody looks at the window, so a notice is due.
    page.evaluate(
        "() => {
          window.__shownNotices = [];
          window.electronAPI.window.isFocused = async () => false;
          window.electronAPI.notifications.show = (notice) => { window.__shownNotices.push(notice); };
        }",
    );
    let shown_events =
        || page.evaluate("() => window.__shownNotices.map((notice) => notice.event ?? null)");
    fire(
        &page,
        "__mockFireTaskAutoMoved",
        &json!([TASK, "lane-6", TITLE, PROJECT]),
    );
    poll(shown_events).to_be(json!(["onPlanComplete"]));

    complete_workflow(&page);
    poll(shown_events).to_be(json!(["onPlanComplete", "onWorkflowComplete"]));
}
