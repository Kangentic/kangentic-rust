//! The notice that an agent has stopped and waits for the user. It comes once for each stop, and only when the user does not see that
//! agent already. A click on it opens the task.
//!
//! An agent that stops can also bring its tab to the front of the terminal panel. That asks the same question: who sees the agent?
use serde_json::{Value, json};

use crate::app::settle_frames;
use crate::board::{open_also, toast_count_right_now};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::one_agent::{OneAgent, PROJECT, SESSION, TASK};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Agent Idle toast > a repeated idle push raises exactly one toast",
        once_for_each_stop,
    ),
    (
        "Agent Idle toast > a session that finishes its turn names the task",
        names_the_task,
    ),
    (
        "Agent Idle toast > a task in a running workflow gets no Agent finished toast when its session goes idle",
        running_workflow,
    ),
    (
        "Agent Idle toast > a task in a paused workflow still gets the Agent finished toast when its session goes idle",
        paused_workflow,
    ),
    (
        "Agent Idle toast > a session waiting on a question says so instead",
        question,
    ),
    (
        "Agent Idle toast > no toast when the setting is off",
        turned_off,
    ),
    (
        "Agent Idle toast > no toast while the task detail window owns the terminal",
        task_window_is_open,
    ),
    (
        "Agent Idle toast > a click on the card opens the task detail",
        opens_the_task,
    ),
    (
        "Agent Idle toast > a session streamed to a paired phone does not toast, unlike an unstreamed sibling",
        seen_on_a_phone,
    ),
    (
        "Auto-focus reads the same ownedSessionIds as the toast > a mobile-streamed session going idle does not steal the bottom panel, unlike the same session once unstreamed",
        tab_of_a_phone,
    ),
    (
        "A card click re-reads the current project at click time > clicking the card after switching away from the toast's project reopens that project instead of opening the detail in place",
        from_another_project,
    ),
]);

const WAIT: u64 = 10_000;
/// A second task whose agent a phone can show.
const PHONE_TASK: &str = "task-phone";
const PHONE_SESSION: &str = "session-phone";
const OTHER_PROJECT: &str = "project-other";

struct App(Page);

impl App {
    #[track_caller]
    fn open() -> Self {
        Self::open_with(OneAgent::default())
    }

    #[track_caller]
    fn open_with(mut agent: OneAgent) -> Self {
        agent.lane = Some("Code Review");
        if agent.task.is_null() {
            agent.task = json!({ "title": "Fix the drag ghost" });
        }
        let app = Self(agent.launch());
        // A notice goes by itself after four seconds, and then nobody could tell whether there was one.
        app.set_toasts(&json!({ "durationSeconds": 60 }));
        app
    }

    /// The task belongs to a workflow in this state.
    #[track_caller]
    fn open_in_workflow(state: &str) -> Self {
        let workflow = json!({
            "id": "workflow-one", "title": "The workflow", "state": state, "draft": null, "color_slot": 5,
            "agent_name": "claude", "source_task_id": null,
        });
        let app = Self::open_with(OneAgent {
            task: json!({
                "title": "Fix the drag ghost", "workflow_id": "workflow-one", "workflow_project_id": PROJECT,
            }),
            before: format!("window.__mockWorkflows = [{{ workflow: {workflow} }}];"),
            ..OneAgent::default()
        });
        // The card shows its workflow as soon as the page knows of it.
        app.0
            .locator(&format!("[data-task-id=\"{TASK}\"]"))
            .get_by_test_id("workflow-card-strip")
            .wait_visible(WAIT);
        app
    }

    /// There is a second task with an agent.
    #[track_caller]
    fn open_with_two_agents() -> Self {
        let app = Self::open_with(OneAgent {
            after: format!(
                "window.__mockPreConfigure((state) => {{
                  const [task] = state.tasks;
                  const [session] = state.sessions;
                  state.tasks.push({{ ...task, id: '{PHONE_TASK}', title: 'Show this one on the phone', session_id: '{PHONE_SESSION}' }});
                  state.sessions.push({{ ...session, id: '{PHONE_SESSION}', taskId: '{PHONE_TASK}' }});
                }});"
            ),
            ..OneAgent::default()
        });
        // The sessions come in an answer of their own, and there is no notice for one that the page does not know.
        let sessions = || {
            app.0.evaluate(
                "() => {
                  const stores = window.__zustandStores;
                  return stores?.project.getState().currentProject ? stores.session.getState().sessions.length : 0;
                }",
            )
        };
        poll(sessions).timeout(WAIT).to_be(2);
        app
    }

    /// Changes the settings of the notices.
    #[track_caller]
    fn set_toasts(&self, settings: &Value) {
        self.0.evaluate_with(
            "(settings) => {
              window.__zustandStores.config.setState(({ config }) => {
                const toasts = { ...config.notifications.toasts, ...settings };
                return { config: { ...config, notifications: { ...config.notifications, toasts } } };
              });
            }",
            settings,
        );
    }

    #[track_caller]
    fn set_sessions(&self, state: &Value) {
        self.0.evaluate_with(
            "(state) => { window.__zustandStores.session.setState(state); }",
            state,
        );
    }

    /// The core says what an agent does. `waits_for` is what one with a question waits for.
    #[track_caller]
    fn say(&self, (session, task): (&str, &str), activity: &str, waits_for: Option<&str>) {
        self.0.evaluate_with(
            "([session, activity, waitKind, project, task]) => {
              const reason = { kind: activity, since: Date.now(), ...(waitKind ? { waitKind } : {}) };
              window.__mockFireActivity(session, activity, reason, project, task);
            }",
            json!([session, activity, waits_for, PROJECT, task]),
        );
    }

    /// An agent works, and then has nothing more to do.
    #[track_caller]
    fn finish_turn(&self, agent: (&str, &str)) {
        self.say(agent, "thinking", None);
        self.say(agent, "idle", None);
    }

    fn toast(&self) -> Locator {
        self.0.get_by_test_id("toast")
    }

    #[track_caller]
    fn expect_title(&self, title: &str) {
        expect(&self.toast().first().get_by_test_id("toast-title")).to_have_text(title);
    }

    #[track_caller]
    fn expect_body(&self, body: &str) {
        expect(&self.toast().first().get_by_test_id("toast-body")).to_have_text(body);
    }

    /// How many notices there are once the page had the time to draw one.
    #[track_caller]
    fn toasts_after_drawing(&self) -> usize {
        settle_frames(&self.0, 2);
        toast_count_right_now(&self.0, "")
    }

    #[track_caller]
    fn opened_task(&self) -> Value {
        self.0
            .evaluate("() => window.__zustandStores.session.getState().detailTaskId ?? null")
    }

    /// The session whose tab the panel shows.
    #[track_caller]
    fn shown_session(&self) -> Value {
        self.0
            .evaluate("() => window.__zustandStores.session.getState().activeSessionId ?? null")
    }

    #[track_caller]
    fn project(&self) -> Value {
        self.0
            .evaluate("() => window.__zustandStores.project.getState().currentProject?.id ?? null")
    }

    /// The projects that the page has asked the core to open.
    #[track_caller]
    fn asked_to_open(&self) -> Value {
        self.0
            .evaluate("() => window.electronAPI.projects.__openCalls")
    }
}

const AGENT: (&str, &str) = (SESSION, TASK);
const PHONE_AGENT: (&str, &str) = (PHONE_SESSION, PHONE_TASK);

/// The core says over and over that an agent is idle, because the reason can change.
fn once_for_each_stop() {
    let app = App::open();
    app.finish_turn(AGENT);
    expect(&app.toast().first()).to_be_visible();
    app.say(AGENT, "idle", None);
    app.say(AGENT, "idle", None);
    assert_eq!(app.toasts_after_drawing(), 1);
}

fn names_the_task() {
    let app = App::open();
    app.finish_turn(AGENT);
    expect(&app.toast().first()).to_be_visible();
    app.expect_title("Agent finished");
    app.expect_body("\"Fix the drag ghost\" is waiting on you.");
    assert_eq!(toast_count_right_now(&app.0, ""), 1);
}

/// A workflow that runs says by itself that a step has ended.
fn running_workflow() {
    let app = App::open_in_workflow("running");
    app.finish_turn(AGENT);
    assert_eq!(app.toasts_after_drawing(), 0);
}

fn paused_workflow() {
    let app = App::open_in_workflow("paused");
    app.finish_turn(AGENT);
    expect(&app.toast().first()).to_be_visible();
    app.expect_title("Agent finished");
}

fn question() {
    let app = App::open();
    app.say(AGENT, "thinking", None);
    app.say(AGENT, "permission", Some("question"));
    expect(&app.toast().first()).to_be_visible();
    app.expect_title("Agent has a question");
    app.expect_body("\"Fix the drag ghost\" is asking you a question.");
    assert_eq!(toast_count_right_now(&app.0, ""), 1);
}

fn turned_off() {
    let app = App::open();
    app.set_toasts(&json!({ "onAgentIdle": false }));
    app.finish_turn(AGENT);
    assert_eq!(app.toasts_after_drawing(), 0);
}

fn task_window_is_open() {
    let app = App::open();
    open_also(&app.0, TASK);
    // The window takes the terminal a frame after it is there.
    let has_terminal = || {
        app.0.evaluate_with(
            "(id) => window.__zustandStores.session.getState().dialogSessionIds.includes(id)",
            SESSION,
        )
    };
    poll(has_terminal).timeout(WAIT).to_be(true);
    app.finish_turn(AGENT);
    assert_eq!(app.toasts_after_drawing(), 0);
}

fn opens_the_task() {
    let app = App::open();
    app.finish_turn(AGENT);
    // It has no button. The whole notice opens the task.
    app.toast().get_by_test_id("toast-body").click();
    poll(|| app.opened_task()).timeout(WAIT).to_be(TASK);
}

fn seen_on_a_phone() {
    let app = App::open_with_two_agents();
    // The first agent shows that a notice comes at all.
    app.finish_turn(AGENT);
    expect(&app.toast().first()).to_be_visible();
    assert_eq!(toast_count_right_now(&app.0, ""), 1);

    app.set_sessions(&json!({ "mobileTerminalStreamedSessionIds": [PHONE_SESSION] }));
    app.finish_turn(PHONE_AGENT);
    assert_eq!(app.toasts_after_drawing(), 1);
}

fn tab_of_a_phone() {
    let app = App::open_with_two_agents();
    app.0.evaluate(
        "() => {
          window.__zustandStores.config.setState(({ config }) => ({ config: { ...config, autoFocusIdleSession: true } }));
        }",
    );
    // The agent whose tab is open works. The tab of one that waits would stay in any case.
    app.set_sessions(&json!({
        "activeSessionId": SESSION,
        "sessionActivity": { SESSION: "thinking" },
        "mobileTerminalStreamedSessionIds": [PHONE_SESSION],
    }));
    app.finish_turn(PHONE_AGENT);
    settle_frames(&app.0, 2);
    assert_eq!(app.shown_session(), json!(SESSION));

    // Without the phone the same agent gets its tab, so it was the phone that kept it away.
    app.set_sessions(&json!({ "mobileTerminalStreamedSessionIds": [] }));
    app.finish_turn(PHONE_AGENT);
    poll(|| app.shown_session())
        .timeout(WAIT)
        .to_be(PHONE_SESSION);
}

/// The notice stays while the user goes to another project. The click has to ask where the user is now, not where they were when it came.
fn from_another_project() {
    let app = App::open_with(OneAgent {
        after: format!(
            "window.__mockPreConfigure((state) => {{
              const [project] = state.projects;
              state.projects.push({{ ...project, id: '{OTHER_PROJECT}', name: 'Somewhere else', path: '/mock/somewhere-else' }});
            }});"
        ),
        ..OneAgent::default()
    });
    app.finish_turn(AGENT);
    expect(&app.toast().first()).to_be_visible();
    app.0.evaluate_with(
        "async (id) => { await window.__zustandStores.project.getState().openProject(id); }",
        OTHER_PROJECT,
    );
    poll(|| app.project()).timeout(WAIT).to_be(OTHER_PROJECT);
    assert_eq!(app.asked_to_open(), json!([OTHER_PROJECT]));

    app.toast().get_by_test_id("toast-body").click();
    // Only a click that knows of the switch opens the first project again.
    poll(|| app.asked_to_open()).to_be(json!([OTHER_PROJECT, PROJECT]));
    poll(|| app.project()).timeout(WAIT).to_be(PROJECT);
    poll(|| app.opened_task()).timeout(WAIT).to_be(TASK);
}
