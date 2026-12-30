//! A project with workflows, for the Workflows page and for the cards of a workflow on the board. It asserts nothing.
use serde::Serialize;
use serde_json::{Value, json};

use crate::app::{load_app, mock_page};
use crate::locator::{Find, Locator};
use crate::page::{Open, Page};

/// The project that is open.
pub const PROJECT: &str = "project-one";

/// What a test has other than the usual. Each object is put over a usual one, by the names of the core, and has at least what is named
/// here. A number where a time belongs, such as in `created_at`, is that many hours from now, so -1 is an hour ago.
///
/// The columns are the usual ones, `lane-0` for To Do up to `lane-6` for Done.
#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowSeed {
    /// The open project. It is called `kangentic`.
    pub project: Value,
    /// More projects, each with `id` and `name`.
    pub other_projects: Vec<Value>,
    /// What some columns have other than the usual, by their names.
    pub columns: Value,
    /// Each with `id` and `title`, and `workflow_id` if it is in one. It is in To Do without a `swimlane_id`, and the first in its column
    /// comes first. A `projectId` puts it on the board of that project alone.
    pub tasks: Vec<Value>,
    /// Tasks that the app has put away, as it does with those that came to Done. They need `swimlane_id` too.
    pub completed: Vec<Value>,
    /// Each with `taskId`, and `activity` if the agent has one. The task gets the id of its session, unless it says `session_id` itself.
    pub sessions: Vec<Value>,
    /// Each with `id`, `title` and `state`, and with `projectId` if it is at home elsewhere. Its own agent has planned it, unless
    /// `agent_name` is null. A `draft` has `tasks`, each with `key` and `title` (see `planned`), and `links` of `blocker` and `blocked`.
    pub workflows: Vec<Value>,
    /// The tasks of a started workflow that wait: `[blocker, blocked]`, by their ids.
    pub links: Vec<[String; 2]>,
    /// Settings, over those of the stand-in for the core.
    pub config: Value,
    /// Settings name an agent for workflows. Without one the pane of a workflow starts none.
    pub starts_agent: bool,
    /// The page is a window of its own, with this `kind` and these `params`. Then `launch` waits for nothing.
    pub pop_out: Value,
    /// The page gets a clock that the test can stop.
    #[serde(skip)]
    pub has_clock: bool,
    /// Runs before the mock, which reads its settings as it loads.
    #[serde(skip)]
    pub before: String,
    /// Another seed, after this one. It may call `__mockPreConfigure` again.
    #[serde(skip)]
    pub after: String,
    /// `None` is 1600 by 950.
    #[serde(skip)]
    pub size: Option<(u32, u32)>,
}

impl WorkflowSeed {
    /// What puts it into the stand-in for the core. `before` and `after` are not in it.
    pub fn seed(&self) -> String {
        let function = include_str!("workflow_seed.js").trim_end();
        format!("({function})({});", json!(self))
    }

    /// Opens the app and waits until the board is there.
    #[track_caller]
    pub fn launch(&self) -> Page {
        let how = Open {
            size: self.size.or(Some((1600, 950))),
            ..Open::default()
        };
        let page = mock_page(&how, &[&self.before], &[&self.seed(), &self.after]);
        if self.has_clock {
            page.install_clock(None);
        }
        load_app(&page);
        if self.pop_out.is_null() {
            page.locator(r#"[data-swimlane-name="To Do"]"#)
                .wait_visible(15_000);
        }
        page
    }
}

/// A task of a draft.
pub fn planned(key: &str, title: &str) -> Value {
    json!({ "key": key, "title": title })
}

/// A link of a draft, by the keys of its tasks.
pub fn planned_link(blocker: &str, blocked: &str) -> Value {
    json!({ "blocker": blocker, "blocked": blocked })
}

/// The links of a started workflow.
pub fn links(pairs: &[(&str, &str)]) -> Vec<[String; 2]> {
    pairs
        .iter()
        .map(|(blocker, blocked)| [(*blocker).to_owned(), (*blocked).to_owned()])
        .collect()
}

/// A card on the canvas, by the key of its task. A task that has started has its id for a key.
pub fn canvas_card(page: &Page, key: &str) -> Locator {
    page.locator(&format!(
        r#"[data-testid="workflow-canvas-card"][data-workflow-task-key="{key}"]"#
    ))
}

/// Presses the button for Back at the side of a mouse and lets it go soon after. All of it is one step in the page, so that no busy
/// computer makes a long press of it.
#[track_caller]
pub fn tap_mouse_back(page: &Page) {
    page.evaluate(
        "async () => {
          const fire = (kind, buttons) => document.body.dispatchEvent(new PointerEvent(kind, {
            button: 3, buttons, pointerType: 'mouse', bubbles: true, cancelable: true,
          }));
          fire('pointerdown', 8);
          await new Promise((resolve) => setTimeout(resolve, 30));
          fire('pointerup', 0);
        }",
    );
}

/// The session of the workflow's agent, once its terminal is there.
#[track_caller]
pub fn agent_session(page: &Page) -> String {
    let pane = page.locator(r#"[data-testid="workflow-agent-terminal-pane"][data-session-id]:not([data-session-id=""])"#);
    let session = pane.get_attribute("data-session-id");
    session.expect("the selector asks for it")
}
