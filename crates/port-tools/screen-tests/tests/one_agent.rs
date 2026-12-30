//! A board with one task whose agent runs, and the bar below it that says how the agent is doing. Many tests need no more than that.
use serde::Serialize;
use serde_json::{Value, json};

use crate::app::{WINDOW, open_app_after};
use crate::locator::{Find, Locator};
use crate::page::{Open, Page};

pub const PROJECT: &str = "project-one";
pub const TASK: &str = "task-one";
pub const SESSION: &str = "session-one";

/// What a test has other than the usual. The fields of an object are put over the usual ones, by the names of the core.
#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OneAgent {
    pub project: Value,
    pub task: Value,
    pub session: Value,
    pub config: Value,
    /// The column of the task. `None` is To Do.
    pub lane: Option<&'static str>,
    /// Such as `idle`. `None` is an agent that has said nothing yet.
    pub activity: Option<&'static str>,
    /// The task never had an agent.
    pub without_session: bool,
    /// Runs before the mock, which reads its settings as it loads.
    #[serde(skip)]
    pub before: String,
    /// Another seed, after this one.
    #[serde(skip)]
    pub after: String,
    /// `None` is the window most tests use.
    #[serde(skip)]
    pub size: Option<(u32, u32)>,
    /// What the page may do without asking, such as `clipboard-read`.
    #[serde(skip)]
    pub permissions: &'static [&'static str],
}

impl OneAgent {
    /// What puts it into the stand-in for the core. `before` and `after` are not in it.
    pub fn seed(&self) -> String {
        let function = include_str!("one_agent.js").trim_end();
        format!("({function})({});", json!(self))
    }

    /// Opens the app and waits until the board is there.
    #[track_caller]
    pub fn launch(&self) -> Page {
        let how = Open {
            size: self.size.or(Some(WINDOW)),
            permissions: self.permissions,
            ..Open::default()
        };
        let page = open_app_after(&how, &[&self.before], &[&self.seed(), &self.after]);
        page.wait_for_selector("text=Kangentic", 15_000);
        page.locator(r#"[data-swimlane-name="To Do"]"#)
            .wait_visible(15_000);
        page
    }
}

/// The bar of the terminal panel. A card on the board has one too.
pub fn context_bar(page: &Page) -> Locator {
    page.locator(r#"[data-testid="usage-bar"].min-h-8"#)
}

/// What an agent says of itself now and then, with this model.
pub fn usage(model: &Value) -> Value {
    json!({
        "model": model,
        "contextWindow": {
            "usedPercentage": 5,
            "usedTokens": 200,
            "cacheTokens": 0,
            "totalInputTokens": 150,
            "totalOutputTokens": 50,
            "contextWindowSize": 200_000,
        },
        "cost": { "totalCostUsd": 0.001, "totalDurationMs": 500 },
    })
}

/// Has the agent say this. Until the first time the bar says that the agent starts.
#[track_caller]
pub fn update_usage(page: &Page, usage: &Value) {
    page.evaluate_with(
        "([session, usage]) => { window.__zustandStores.session.getState().updateUsage(session, usage); }",
        json!([SESSION, usage]),
    );
}
