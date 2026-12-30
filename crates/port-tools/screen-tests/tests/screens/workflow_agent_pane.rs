//! The pane beside the canvas of a workflow, with the agent that plans it. Without these tests an agent can start before the user has
//! chosen one, or on a plan that is finished already. The pane can stay empty without a reason, or lose the width that the user gave it.
use serde_json::{Value, json};

use crate::app::{computed_color, settle_frames};
use crate::expect::{expect, poll, until_it_passes};
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::{Page, console_lines, page_errors};
use crate::runner::File;
use crate::workflow_seed::{PROJECT, WorkflowSeed, agent_session};
use crate::workflows_page::{
    close_workflows_page, open_workflow_on_page, restore_workflows_page, switch_workflow_on_page,
};

pub const FILE: File = File::free(&[
    (
        "the pane header opens the terminal find bar, and Escape closes it",
        find_bar,
    ),
    (
        "opening a workflow opens its agent in the pane, and Pause and Resume stop and restart it",
        pause_and_resume,
    ),
    (
        "deleting a workflow ends its agent: the session leaves the list and the renderer hears the removal",
        deleted_workflow,
    ),
    (
        "the pane's header sits on the raised fill, and its collapse control is named Collapse agent",
        header,
    ),
    (
        "an agent whose conversation could not be resumed says it started a new one, until closed or resumed",
        started_over,
    ),
    (
        "the pane folds to a strip, which unmounts its terminal, and back",
        strip_and_back,
    ),
    (
        "the folded strip draws the agent's wait as the card does: bubble for a question, shield for an approval, envelope for a finished turn",
        strip_marks,
    ),
    (
        "while the agent works, Start and Add task wait with the reason, and the canvas says why",
        plan_waits,
    ),
    (
        "an agent that cannot run says why, with no terminal",
        cannot_run,
    ),
    (
        "with no Workflow agent chosen > the pane asks for one in place of the terminal, and starts no agent",
        none_chosen,
    ),
    (
        "with no Workflow agent chosen > Open Settings lands on Workflows, Workflow agent first, and choosing an agent shows Model and Effort",
        way_to_settings,
    ),
    (
        "with no Workflow agent chosen > the agent starts when Settings closes with the choice made, not while it is open",
        starts_as_settings_close,
    ),
    (
        "when main refuses a start the pane expected to run, it asks for the setting, and a Settings round trip retries the open once",
        refused_start,
    ),
    (
        "a paused agent whose setting becomes incomplete shows the setup state, with no Pause or Resume",
        paused_without_setting,
    ),
    (
        "the pane starts its agent without waiting for the agent list",
        no_agent_list,
    ),
    (
        "an agent that is not installed says so, and a Settings round trip after installing it starts the agent",
        not_installed,
    ),
    (
        "a Workflow agent that cannot launch read-only starts, and the workflow records it",
        other_agent,
    ),
    (
        "a workflow whose agent ran but kept no conversation id gets a terminal for the Workflow agent setting",
        no_conversation_kept,
    ),
    (
        "a workflow whose conversation id is known gets a terminal for the agent that holds it, not the setting",
        conversation_kept,
    ),
    (
        "an agent that exited stays exited when Settings opens and closes",
        exited_agent,
    ),
    (
        "the page lies over the board and leaves its sidebar and bottom panel as they were",
        page_over_board,
    ),
    (
        "a workflow another session created opens with no agent and the pane folded, and Ask for changes starts it",
        planned_elsewhere,
    ),
    (
        "the fold leaves the pane's own collapse alone",
        fold_and_collapse,
    ),
    (
        "one expand click lifts both the fold and the pane's own collapse",
        one_expand_click,
    ),
    (
        "a plan no agent has seen, with no Workflow agent chosen, arrives folded and asks main for nothing",
        unseen_plan_none_chosen,
    ),
    (
        "a plan no agent has seen keeps its notice with Settings open, and is not held for the close",
        unseen_plan_and_settings,
    ),
    (
        "the pane opens the agent's conversation once it has one",
        conversation,
    ),
    (
        "dragging the pane's edge widens it, and the width is kept",
        wider,
    ),
    (
        "a width that fails to save snaps back to the stored width, with no unhandled rejection",
        refused_width,
    ),
    (
        "a drag pressed while the last one's save is pending starts from the width on screen, and only the newest save lets go of it",
        drag_during_save,
    ),
    (
        "a docked drag stops where the canvas keeps its minimum, so the pane stays docked",
        widest,
    ),
    (
        "a window that jumps narrower floats the pane without a frame of zero-width canvas",
        narrower_window,
    ),
    (
        "in a narrow view the open pane lies over the canvas instead of taking its width",
        narrow_window,
    ),
]);

const THEME_TOKENS: &str = "wf-draft";
const ICON_SET: &str = "wf-second";
/// The session that is there before the page loads.
const RECORDED_SESSION: &str = "wf-draft-agent-session";
const UNSEEN_PLAN: &str = "The workflow agent has not seen this plan";

/// Settings with all that a start needs.
fn chosen_agent() -> Value {
    json!({ "agent": "claude", "model": "haiku", "effort": "low" })
}

/// A plan with one task. `planner` is the agent that made it. Without one another session made it, over the tools for agents.
fn theme_tokens(planner: Option<&str>) -> Value {
    json!({
        "id": THEME_TOKENS, "title": "Theme tokens", "state": "draft", "color_slot": 2, "agent_name": planner,
        "draft": { "tasks": [{ "key": "task-1", "title": "Token table", "description": "Planned." }] },
    })
}

fn icon_set(planner: Option<&str>) -> Value {
    json!({
        "id": ICON_SET, "title": "Icon set", "state": "draft", "color_slot": 3, "agent_name": planner,
        "draft": { "tasks": [{ "key": "task-2", "title": "Icon table", "description": "Planned." }] },
    })
}

fn seed_with(workflows: Vec<Value>) -> WorkflowSeed {
    WorkflowSeed {
        workflows,
        config: json!({ "workflows": chosen_agent() }),
        size: Some((1700, 950)),
        ..WorkflowSeed::default()
    }
}

/// A workflow that its own agent has planned.
fn seed() -> WorkflowSeed {
    seed_with(vec![theme_tokens(Some("claude"))])
}

/// Settings name no agent for workflows.
fn without_choice(seed: WorkflowSeed) -> WorkflowSeed {
    WorkflowSeed {
        config: Value::Null,
        ..seed
    }
}

/// Codex ran for the workflow, and its session is still there. A live session keeps the stand-in for the core from writing down the agent
/// of the settings in its place. `conversation` is null when nobody knows the id of it.
fn ran_on_codex(conversation: &Value) -> WorkflowSeed {
    let mut workflow = theme_tokens(Some("codex"));
    workflow["agent_session_id"] = conversation.clone();
    workflow["agent_cwd"] = json!("/mock/project");
    WorkflowSeed {
        sessions: vec![json!({
            "id": RECORDED_SESSION, "taskId": THEME_TOKENS, "workflowId": THEME_TOKENS, "pid": null, "shell": "/bin/bash",
            "cwd": "/mock/project", "transient": true, "commandTerminalSlot": null, "commandTerminalBranch": null,
            "commandTerminalLabel": null, "isolatedSwimlaneId": null, "agentSessionId": conversation,
        })],
        ..seed_with(vec![workflow])
    }
}

/// The page with the workflow "Theme tokens" open.
struct View {
    page: Page,
}

impl View {
    #[track_caller]
    fn open(seed: &WorkflowSeed) -> Self {
        Self::of(seed.launch())
    }

    /// The pane judges the setting only once it has the list of agents. A case about that waits for the list first, so that the pane
    /// has it from its first frame on.
    #[track_caller]
    fn open_with_agent_list(seed: &WorkflowSeed) -> Self {
        let page = seed.launch();
        page.wait_for_function(
            "() => window.__zustandStores.config.getState().agentListLoaded === true",
            (),
            15_000,
        );
        Self::of(page)
    }

    #[track_caller]
    fn of(page: Page) -> Self {
        open_workflow_on_page(&page, Some("Theme tokens"));
        Self { page }
    }

    fn by_id(&self, id: &str) -> Locator {
        self.page.get_by_test_id(id)
    }

    fn pane(&self) -> Locator {
        self.by_id("workflow-agent-pane")
    }

    #[track_caller]
    fn click(&self, id: &str) {
        self.by_id(id).click();
    }

    #[track_caller]
    fn expect_visible(&self, id: &str) {
        expect(&self.by_id(id)).to_be_visible();
    }

    #[track_caller]
    fn expect_none(&self, id: &str) {
        expect(&self.by_id(id)).to_have_count(0);
    }

    #[track_caller]
    fn expect_enabled(&self, id: &str) {
        expect(&self.by_id(id)).to_be_enabled();
    }

    #[track_caller]
    fn expect_attribute(&self, id: &str, name: &str, value: &str) {
        expect(&self.by_id(id)).to_have_attribute(name, value);
    }

    #[track_caller]
    fn expect_pane(&self, name: &str, value: &str) {
        self.expect_attribute("workflow-agent-pane", name, value);
    }

    #[track_caller]
    fn leave_and_come_back(&self) {
        close_workflows_page(&self.page);
        restore_workflows_page(&self.page);
    }

    /// What the core tells of the agent's activity. A `reason` to wait began two seconds ago. It is null for an agent without one.
    #[track_caller]
    fn tell_activity(&self, session: &str, state: &str, reason: &Value) {
        self.page.evaluate_with(
            "([session, state, reason, project, workflow]) => {
              const since = Date.now() - 2000;
              window.__mockFireActivity(session, state, reason && { ...reason, since }, project, workflow);
            }",
            json!([session, state, reason, PROJECT, THEME_TOKENS]),
        );
    }

    /// What the core tells after each change of a workflow. The page then reads the workflow again.
    #[track_caller]
    fn tell_change(&self) {
        self.page.evaluate_with(
            "([projectId, workflowId]) => { window.__mockFireWorkflowChanged({ projectId, workflowId }); }",
            [PROJECT, THEME_TOKENS],
        );
    }

    /// The agent could not go on with its conversation, so the core starts a new one. The answer is the new session.
    #[track_caller]
    fn start_over(&self) -> String {
        self.page.read(
            "(workflow) => window.__mockWorkflowAgentStartOver(workflow)",
            THEME_TOKENS,
        )
    }

    /// The sessions of all agents of workflows, each with its state.
    #[track_caller]
    fn agent_sessions(&self) -> Vec<(String, String)> {
        self.page.read(
            "async () => (await window.electronAPI.sessions.list())
              .filter((session) => session.workflowId).map((session) => [session.id, session.status])",
            (),
        )
    }

    /// How often the pane has asked the core to open its agent. Resume is another question.
    #[track_caller]
    fn open_count(&self) -> u32 {
        self.page
            .read("() => window.__mockWorkflowAgentOpenCount ?? 0", ())
    }

    /// The agent that the core has written down for the workflow, and the id of its conversation.
    #[track_caller]
    fn recorded_run(&self) -> Value {
        self.page.evaluate_with(
            "async ([project, id]) => {
              const all = await window.electronAPI.workflows.list(project);
              const workflow = all.find((summary) => summary.workflow.id === id)?.workflow;
              return [workflow?.agent_name ?? null, workflow?.agent_session_id ?? null];
            }",
            [PROJECT, THEME_TOKENS],
        )
    }

    /// Something that the page keeps about workflows.
    #[track_caller]
    fn kept(&self, name: &str) -> Value {
        self.page.evaluate_with(
            "(name) => window.__zustandStores.workflow.getState()[name]",
            name,
        )
    }

    /// Whether the user has collapsed the pane. It folds by itself too, for a plan that its agent has not seen, and that is not this.
    #[track_caller]
    fn is_collapsed_by_user(&self) -> Value {
        self.kept("agentPaneCollapsed")
    }

    #[track_caller]
    fn pick_icon_set(&self) {
        switch_workflow_on_page(&self.page, "Icon set");
        poll(|| self.kept("selectedWorkflowId")).to_be(ICON_SET);
    }

    /// Writes the setting as its card in Settings does.
    #[track_caller]
    fn choose_agent(&self, choice: &Value) {
        self.page.evaluate_with(
            "async (workflows) => {
              await window.electronAPI.config.set({ workflows });
              await window.__zustandStores.config.getState().loadConfig();
            }",
            choice,
        );
    }

    /// By the button in the pane that asks for an agent.
    #[track_caller]
    fn open_settings_from_pane(&self) {
        until_it_passes(12_000, || {
            if !self.by_id("settings-panel").is_visible() {
                self.click("workflow-agent-setup-open-settings");
            }
            expect(&self.by_id("settings-card-workflow-agent"))
                .timeout(2_000)
                .to_be_visible();
        });
    }

    #[track_caller]
    fn open_settings_from_title_bar(&self) {
        self.click("settings-button");
        self.expect_visible("settings-panel");
    }

    #[track_caller]
    fn close_settings(&self) {
        self.page.press("Escape");
        self.expect_none("settings-panel");
    }

    #[track_caller]
    fn width(&self) -> f64 {
        self.pane().bounding_box().width
    }

    #[track_caller]
    fn canvas_width(&self) -> f64 {
        self.page.locator(".workflow-canvas").bounding_box().width
    }

    /// The width that the core has for the pane.
    #[track_caller]
    fn saved_width(&self) -> Option<f64> {
        self.page.read(
            "async () => (await window.electronAPI.config.getGlobal()).workflows?.agentPaneWidth ?? null",
            (),
        )
    }

    /// The width that the page has read back from the core.
    #[track_caller]
    fn known_width(&self) -> Option<f64> {
        self.page.read(
            "() => window.__zustandStores.config.getState().config.workflows?.agentPaneWidth ?? null",
            (),
        )
    }

    /// Drags the edge of the pane, and gives back the errors that the window told of meanwhile. One is that of an observer of sizes that
    /// never comes to rest. It shows only when the moves come as fast as from a hand, one for each frame. Moves sent from here are slower,
    /// so the page makes them itself.
    #[track_caller]
    fn drag_edge(&self, distance: f64) -> Vec<String> {
        self.page.read(
            r#"async (distance) => {
              const errors = [];
              const onError = (event) => errors.push(event.message);
              window.addEventListener('error', onError);
              const handle = document.querySelector('[data-testid="workflow-agent-pane-resize"]');
              const box = handle.getBoundingClientRect();
              const startX = box.left + box.width / 2;
              const clientY = box.top + box.height / 2;
              const frames = 20;
              const nextFrame = () => new Promise((resolve) => requestAnimationFrame(resolve));
              const send = (target, kind, clientX) => {
                target.dispatchEvent(new MouseEvent(kind, { bubbles: true, button: 0, clientX, clientY }));
              };
              send(handle, 'mousedown', startX);
              for (let frame = 1; frame <= frames; frame += 1) {
                await nextFrame();
                send(document, 'mousemove', startX + (distance * frame) / frames);
              }
              await nextFrame();
              send(document, 'mouseup', startX + distance);
              await nextFrame();
              await nextFrame();
              window.removeEventListener('error', onError);
              return errors;
            }"#,
            distance,
        )
    }

    #[track_caller]
    fn drag_edge_without_error(&self, distance: f64) {
        assert_eq!(self.drag_edge(distance), Vec::<String>::new());
    }

    /// Has each save of a width wait in the page until the test lets it go. Then it goes on unchanged, as all other saves do at once.
    #[track_caller]
    fn hold_width_saves(&self) {
        self.page.evaluate(
            "() => {
              window.__widthSaves = [];
              window.__widthSaveGates = [];
              const set = window.electronAPI.config.set;
              window.electronAPI.config.set = async (partial) => {
                const width = partial.workflows?.agentPaneWidth;
                if (width === undefined) return set(partial);
                window.__widthSaves.push(width);
                await new Promise((resolve) => { window.__widthSaveGates.push(resolve); });
                return set(partial);
              };
            }",
        );
    }

    /// The widths of the saves that were held, in their order.
    #[track_caller]
    fn held_widths(&self) -> Vec<f64> {
        self.page.read("() => window.__widthSaves", ())
    }

    #[track_caller]
    fn release_width_save(&self, place: usize) {
        self.page
            .evaluate_with("(place) => { window.__widthSaveGates[place](); }", place);
    }
}

fn find_bar() {
    let view = View::open(&seed());
    view.expect_visible("workflow-agent-terminal");
    view.click("workflow-agent-find");
    expect(&view.by_id("terminal-find-input")).to_be_focused();
    view.expect_attribute("workflow-agent-find", "aria-pressed", "true");

    view.page.press("Escape");
    view.expect_none("terminal-find-bar");
    view.expect_attribute("workflow-agent-find", "aria-pressed", "false");
}

fn pause_and_resume() {
    let view = View::open(&seed());
    expect(&view.pane()).to_be_visible();
    expect(&view.pane()).to_contain_text("Workflow agent");
    view.expect_visible("workflow-agent-terminal");
    let session = agent_session(&view.page);
    // The core sends what a terminal writes only for the sessions that the page names here.
    let is_streamed = || {
        view.page.evaluate_with(
            "(id) => (window.electronAPI.sessions.__setFocusedCalls.at(-1) ?? []).includes(id)",
            &session,
        )
    };
    poll(is_streamed).to_be(true);

    view.click("workflow-agent-toggle");
    view.expect_visible("workflow-agent-resume");
    view.expect_none("workflow-agent-terminal");
    view.click("workflow-agent-resume");
    view.expect_visible("workflow-agent-terminal");
}

fn deleted_workflow() {
    let view = View::open(&seed());
    let session = agent_session(&view.page);
    let sessions = || -> Vec<String> {
        view.page.read(
            "async (workflow) => (await window.electronAPI.sessions.list())
              .filter((session) => session.workflowId === workflow).map((session) => session.id)",
            THEME_TOKENS,
        )
    };
    let before = sessions();
    assert!(before.contains(&session), "{before:?}");
    view.page.evaluate(
        "() => {
          window.__removedIds = [];
          window.electronAPI.sessions.onRemoved((id) => { window.__removedIds.push(id); });
        }",
    );

    view.click("workflow-name");
    view.click("workflow-delete");
    view.click("workflow-delete-confirm-confirm");
    view.expect_visible("workflows-list");

    poll(sessions).to_be(Vec::<String>::new());
    let removed: Vec<String> = view.page.read("() => window.__removedIds", ());
    assert!(removed.contains(&session), "{removed:?}");
}

fn header() {
    let view = View::open(&seed());
    let header = view.by_id("workflow-agent-pane-header");
    expect(&header).to_contain_text("Workflow agent");
    assert_eq!(
        header.evaluate("(element) => getComputedStyle(element).backgroundColor"),
        computed_color(&view.page, "var(--color-surface-raised)")
    );
    let collapse = view.by_id("workflow-agent-pane-collapse");
    expect(&collapse).to_have_accessible_name("Collapse agent");
    expect(&collapse).to_have_attribute("aria-label", "Collapse agent");
}

fn started_over() {
    let view = View::open(&seed());
    let first = agent_session(&view.page);
    let line = view.by_id("workflow-agent-started-over");
    expect(&line).to_have_count(0);

    // The pane is open and has its answer when this happens.
    let second = view.start_over();
    assert_ne!(second, first);
    expect(&line).to_have_text(
        "The earlier conversation could not be resumed, so the agent started a new one.",
    );
    view.expect_attribute("workflow-agent-terminal-pane", "data-session-id", &second);

    // Once closed it stays closed, also when the user leaves the page and comes back.
    view.click("workflow-agent-started-over-dismiss");
    expect(&line).to_have_count(0);
    view.leave_and_come_back();
    view.expect_visible("workflow-agent-terminal");
    expect(&line).to_have_count(0);

    // The next time it says so again. A pause keeps the line, and a resume that works ends it.
    view.start_over();
    expect(&line).to_be_visible();
    view.click("workflow-agent-toggle");
    view.expect_visible("workflow-agent-resume");
    expect(&line).to_be_visible();
    view.click("workflow-agent-resume");
    view.expect_visible("workflow-agent-terminal");
    view.tell_change();
    expect(&line).to_have_count(0);
}

fn strip_and_back() {
    let view = View::open(&seed());
    view.click("workflow-agent-pane-collapse");
    view.expect_pane("data-collapsed", "true");
    view.expect_none("workflow-agent-terminal");
    view.click("workflow-agent-pane-expand");
    view.expect_pane("data-collapsed", "false");
    view.expect_visible("workflow-agent-terminal");
}

/// The strip is all that a folded pane shows of its agent. A question and a wait of an unknown kind look the same, so only the approval
/// fails when the strip does not look at the kind.
fn strip_marks() {
    let view = View::open(&seed());
    let session = agent_session(&view.page);
    view.click("workflow-agent-pane-collapse");
    view.expect_pane("data-collapsed", "true");
    let strip = view.pane().locator(r#"span[role="img"]"#);
    let mark = strip.locator("svg[data-mark]");
    // Nobody has told of its activity yet, and that looks like a finished turn.
    expect(&mark).to_have_attribute("data-mark", "agent-idle");
    expect(&strip).to_have_accessible_name("Workflow agent is waiting for you");

    let waits = [
        (
            json!({ "kind": "permission", "waitKind": "question" }),
            "agent-question",
        ),
        (
            json!({ "kind": "permission", "waitKind": "approval" }),
            "agent-approval",
        ),
        (json!({ "kind": "permission" }), "agent-question"),
    ];
    for (reason, wanted) in waits {
        view.tell_activity(&session, "permission", &reason);
        expect(&mark).to_have_attribute("data-mark", wanted);
        expect(&strip).to_have_accessible_name("Workflow agent is waiting for you");
    }

    view.tell_activity(&session, "idle", &json!({ "kind": "idle" }));
    expect(&mark).to_have_attribute("data-mark", "agent-idle");
    view.tell_activity(&session, "thinking", &Value::Null);
    expect(&mark).to_have_attribute("data-mark", "agent-working");
    expect(&strip).to_have_accessible_name("Workflow agent is working");
}

fn plan_waits() {
    let view = View::open(&seed());
    let session = agent_session(&view.page);
    let working = view.by_id("workflow-agent-working");
    let start = view.by_id("workflow-start");
    let add_task = view.by_id("workflow-add-task");
    let reason = "Available when the workflow agent finishes";
    expect(&working).to_have_attribute("data-working", "false");

    view.tell_activity(&session, "thinking", &Value::Null);
    expect(&working).to_have_attribute("data-working", "true");
    expect(&working).to_contain_text("Workflow agent is working");
    expect(&start).to_be_disabled();
    expect(&start).to_have_accessible_description(pattern(reason, ""));
    expect(&add_task).to_be_disabled();
    expect(&add_task).to_have_accessible_description(reason);

    // The words are at the top left, Add task at the bottom right, and the two tools for the view beside each other at the bottom left.
    let canvas = view.by_id("workflow-canvas").bounding_box();
    let label = view.by_id("workflow-agent-working-label").bounding_box();
    let fit_view = view.by_id("workflow-fit-view").bounding_box();
    let auto_layout = view.by_id("workflow-auto-layout").bounding_box();
    let button = add_task.bounding_box();
    let gap = label.x - canvas.x;
    assert!(gap < 24.0, "{gap}");
    let gap = label.y - canvas.y;
    assert!(gap < 24.0, "{gap}");
    let gap = canvas.right() - button.right();
    assert!(gap < 24.0, "{gap}");
    let gap = canvas.bottom() - button.bottom();
    assert!(gap < 40.0, "{gap}");
    let gap = auto_layout.x - fit_view.right();
    assert!(gap < 12.0, "{gap}");
    let gap = button.x - auto_layout.right();
    assert!(gap > 0.0, "{gap}");

    view.tell_activity(&session, "idle", &Value::Null);
    expect(&working).to_have_attribute("data-working", "false");
    expect(&start).to_be_enabled();
    expect(&add_task).to_be_enabled();
}

fn cannot_run() {
    let reason = "The workflow agent works through Kangentic's MCP server, which is off. Turn it on in Settings, MCP Server.";
    let view = View::open(&WorkflowSeed {
        after: format!("window.__mockWorkflowAgentUnavailable = {};", json!(reason)),
        ..seed()
    });
    expect(&view.by_id("workflow-agent-unavailable")).to_have_text(reason);
    view.expect_none("workflow-agent-terminal");
    view.expect_none("workflow-agent-toggle");
}

/// The pane once started the usual agent of the project, with its dearest model, though the user had never chosen one for workflows.
fn none_chosen() {
    let view = View::open(&without_choice(seed()));
    let setup = view.by_id("workflow-agent-setup");
    expect(&setup).to_be_visible();
    expect(&setup).to_contain_text("Choose a workflow agent");
    expect(&setup).to_contain_text("It plans your workflows, and starts when you close Settings.");
    view.expect_pane("data-agent-state", "setup");
    view.expect_none("workflow-agent-terminal");
    view.expect_none("workflow-agent-toggle");
    let agents = view.agent_sessions();
    assert!(agents.is_empty(), "{agents:?}");
}

fn way_to_settings() {
    let view = View::open(&without_choice(seed()));
    view.open_settings_from_pane();
    let cards = view
        .by_id("settings-panel")
        .locator(r#"section[data-testid^="settings-card-"]"#);
    expect(&cards.first()).to_have_attribute("data-testid", "settings-card-workflow-agent");
    view.expect_none("workflow-agent-setting-model");

    view.click("workflow-agent-setting-agent");
    view.click("workflow-agent-setting-agent-option-claude");

    view.expect_visible("workflow-agent-setting-model");
    view.expect_visible("workflow-agent-setting-effort");
}

fn starts_as_settings_close() {
    let view = View::open(&without_choice(seed()));
    view.open_settings_from_pane();
    view.choose_agent(&chosen_agent());
    // The choice is made, but Settings are open. What the user picks next has to count for the first run too.
    let card = view.by_id("settings-card-workflow-agent");
    expect(&card.get_by_test_id("workflow-agent-setting-effort")).to_be_visible();
    let setup = view.by_id("workflow-agent-setup");
    expect(&setup).to_be_visible();
    expect(&setup).to_have_attribute("data-setting", "chosen");
    expect(&setup).to_contain_text("Workflow agent chosen");
    expect(&setup).to_contain_text("It starts when you close Settings.");
    view.expect_none("workflow-agent-setup-open-settings");
    view.expect_pane("data-agent-state", "setup");
    view.expect_none("workflow-agent-terminal");

    view.close_settings();
    view.expect_visible("workflow-agent-terminal");
    view.expect_none("workflow-agent-setup");
}

/// The core looks at the setting itself, so it can refuse what the pane took for complete. The user mends that in Settings. So opening them
/// forgets the refusal, closing them tries once more, and nothing else does.
fn refused_start() {
    let view = View::open(&WorkflowSeed {
        after: "window.__mockWorkflowAgentSetupNeededOnce = true;".to_owned(),
        ..seed()
    });
    let setup = view.by_id("workflow-agent-setup");
    expect(&setup).to_have_attribute("data-setting", "needed");
    view.expect_pane("data-agent-state", "setup");
    view.expect_none("workflow-agent-terminal");
    assert_eq!(view.open_count(), 1);
    // Time for a second try that should not come.
    settle_frames(&view.page, 5);
    assert_eq!(view.open_count(), 1);

    view.open_settings_from_pane();
    expect(&setup).to_have_attribute("data-setting", "chosen");
    assert_eq!(view.open_count(), 1);

    view.close_settings();
    view.expect_visible("workflow-agent-terminal");
    expect(&setup).to_have_count(0);
    expect(&view.pane())
        .not()
        .to_have_attribute("data-agent-state", "setup");
    assert_eq!(view.open_count(), 2);

    // The agent runs now, so Settings start nothing any more.
    view.open_settings_from_title_bar();
    view.close_settings();
    settle_frames(&view.page, 5);
    assert_eq!(view.open_count(), 2);
    view.expect_visible("workflow-agent-terminal");
}

/// The core would refuse to resume an agent whose setting is not complete. So the pane asks for the setting, and offers no Resume.
fn paused_without_setting() {
    let view = View::open(&seed());
    view.expect_visible("workflow-agent-terminal");
    view.click("workflow-agent-toggle");
    view.expect_visible("workflow-agent-resume");
    expect(&view.by_id("workflow-agent-toggle")).to_have_count(1);

    view.choose_agent(&json!({ "agent": null, "model": null, "effort": null }));
    view.expect_attribute("workflow-agent-setup", "data-setting", "needed");
    view.expect_pane("data-agent-state", "setup");
    view.expect_none("workflow-agent-toggle");
    view.expect_none("workflow-agent-resume");

    view.choose_agent(&chosen_agent());
    view.expect_visible("workflow-agent-resume");
    expect(&view.by_id("workflow-agent-toggle")).to_have_count(1);
    view.expect_none("workflow-agent-setup");
}

/// The core judges the setting itself, so a pane that never gets the list of agents can still open.
fn no_agent_list() {
    let view = View::open(&WorkflowSeed {
        after: "window.__mockAgentListRejects = true;".to_owned(),
        ..seed()
    });
    view.expect_visible("workflow-agent-terminal");
    // Without this the pane could have had a list after all.
    let list = view.page.evaluate(
        "() => {
          const { agentListLoaded, agentList } = window.__zustandStores.config.getState();
          return { agentListLoaded, agentCount: agentList.length };
        }",
    );
    assert_eq!(list, json!({ "agentListLoaded": false, "agentCount": 0 }));
    view.expect_none("workflow-agent-setup");
    assert_eq!(view.open_count(), 1);
}

/// The choice is made, so the pane does not ask for one. It says what is missing.
fn not_installed() {
    let view = View::open(&WorkflowSeed {
        after: "window.__mockAgentListOverrides = { claude: { found: false } };".to_owned(),
        ..seed()
    });
    let unavailable = view.by_id("workflow-agent-unavailable");
    expect(&unavailable).to_have_text("Kangentic cannot find Claude Code on this machine.");
    view.expect_pane("data-agent-state", "unavailable");
    view.expect_none("workflow-agent-setup");
    view.expect_none("workflow-agent-terminal");
    assert_eq!(view.open_count(), 1);

    // Now it is installed. The page still has its old list, and the next try must not depend on that.
    view.page
        .evaluate("() => { window.__mockAgentListOverrides = {}; }");
    view.open_settings_from_title_bar();
    // Opening the Settings takes the old reason away and holds the start.
    view.expect_attribute("workflow-agent-setup", "data-setting", "chosen");
    expect(&unavailable).to_have_count(0);
    assert_eq!(view.open_count(), 1);

    view.close_settings();
    view.expect_visible("workflow-agent-terminal");
    expect(&unavailable).to_have_count(0);
    assert_eq!(view.open_count(), 2);
    settle_frames(&view.page, 5);
    assert_eq!(view.open_count(), 2);
}

/// Each agent that reaches the app's tools can plan a workflow, also one that has no mode in which it only reads.
fn other_agent() {
    let view = View::open(&WorkflowSeed {
        config: json!({ "workflows": { "agent": "codex", "model": "gpt-5", "effort": null } }),
        after: "window.__mockAgentListOverrides = {
          codex: {
            found: true, path: '/usr/bin/codex', version: '1.0.0',
            capabilities: { supportsModelOverride: true, models: ['gpt-5'], effortLevels: [] },
          },
        };"
        .to_owned(),
        ..seed()
    });
    view.expect_visible("workflow-agent-terminal");
    view.expect_none("workflow-agent-setup");
    assert_eq!(view.recorded_run()[0], "codex");
}

/// The terminal is that of the agent the core would resume, because pasting a picture works another way in each. Without the id of a
/// conversation there is nothing to resume, so the setting counts and not the name that was written down.
fn no_conversation_kept() {
    let view = View::open(&ran_on_codex(&Value::Null));
    assert_eq!(view.recorded_run(), json!(["codex", null]));
    let terminal = view.by_id("workflow-agent-terminal-pane");
    expect(&terminal).to_have_attribute("data-session-id", RECORDED_SESSION);
    expect(&terminal).to_have_attribute("data-agent-name", "claude");
}

fn conversation_kept() {
    let id = "recorded-codex-conversation";
    let view = View::open(&ran_on_codex(&json!(id)));
    assert_eq!(view.recorded_run(), json!(["codex", id]));
    let terminal = view.by_id("workflow-agent-terminal-pane");
    expect(&terminal).to_have_attribute("data-session-id", RECORDED_SESSION);
    expect(&terminal).to_have_attribute("data-agent-name", "codex");
}

/// An open resumes the conversation of an agent that has exited. Whoever only changes the theme has not asked for that.
fn exited_agent() {
    let view = View::open(&seed());
    view.expect_visible("workflow-agent-terminal");
    view.page.evaluate_with(
        "(workflow) => { window.__mockWorkflowAgentExit(workflow); }",
        THEME_TOKENS,
    );
    view.expect_visible("workflow-agent-resume");

    view.open_settings_from_title_bar();
    view.close_settings();

    view.expect_visible("workflow-agent-resume");
    view.expect_none("workflow-agent-terminal");
    let agents = view.agent_sessions();
    assert!(
        agents.iter().all(|(_, state)| state == "exited"),
        "{agents:?}"
    );
}

fn page_over_board() {
    let view = View::open(&seed());
    let sidebar = view.by_id("sidebar-area");
    let is_open = sidebar.get_attribute("data-open");
    let bottom_panel = view.by_id("terminal-panel-container");
    expect(&bottom_panel).to_have_count(1);
    close_workflows_page(&view.page);
    expect(&sidebar).to_have_attribute("data-open", is_open.as_deref().unwrap_or("true"));
    expect(&bottom_panel).to_have_count(1);
}

/// Such a plan once opened with a new agent that planned it all again. Start waited for its whole turn, and it could save over the plan.
fn planned_elsewhere() {
    let view = View::open(&seed_with(vec![theme_tokens(None)]));
    let notice = view.by_id("workflow-agent-plan-saved");
    view.expect_pane("data-folded", "true");
    expect(&notice).to_have_count(0);
    view.expect_none("workflow-agent-terminal");
    // Nothing holds the plan.
    view.expect_attribute("workflow-agent-working", "data-working", "false");
    view.expect_enabled("workflow-start");
    view.expect_enabled("workflow-add-task");

    // The open pane says why no agent runs.
    view.click("workflow-agent-pane-expand");
    view.expect_pane("data-collapsed", "false");
    view.expect_pane("data-agent-state", "starts-on-request");
    expect(&notice.get_by_role(&Role::of("heading"))).to_have_text(UNSEEN_PLAN);
    view.expect_none("workflow-agent-toggle");
    expect(&view.by_id("workflow-agent-conversation")).to_be_disabled();

    // On the next visit it is folded again, and still nothing starts.
    view.leave_and_come_back();
    poll(|| view.open_count()).until(|count| *count >= 2);
    view.expect_pane("data-folded", "true");
    view.expect_none("workflow-agent-terminal");

    // Once an agent has run, the pane opens as the user has left it.
    view.click("workflow-agent-pane-expand");
    view.click("workflow-agent-ask-for-changes");
    view.expect_visible("workflow-agent-terminal");
    expect(&notice).to_have_count(0);
    view.leave_and_come_back();
    view.expect_pane("data-collapsed", "false");
    view.expect_visible("workflow-agent-terminal");
}

/// The fold belongs to one workflow and the collapse to the user. So a fold does not go along to the next workflow, and a collapse lasts.
fn fold_and_collapse() {
    let view = View::open(&seed_with(vec![
        theme_tokens(None),
        icon_set(Some("claude")),
    ]));
    poll(|| view.kept("selectedWorkflowId")).to_be(THEME_TOKENS);
    view.expect_pane("data-collapsed", "true");
    view.expect_pane("data-folded", "true");
    assert_eq!(view.is_collapsed_by_user(), false);

    view.pick_icon_set();
    view.expect_pane("data-collapsed", "false");
    view.expect_visible("workflow-agent-terminal");
    assert_eq!(view.is_collapsed_by_user(), false);

    view.click("workflow-agent-pane-collapse");
    view.expect_pane("data-collapsed", "true");
    view.expect_pane("data-folded", "false");
    view.leave_and_come_back();
    // It is still this workflow, so the strip is not the fold of the other one.
    poll(|| view.kept("selectedWorkflowId")).to_be(ICON_SET);
    view.expect_pane("data-collapsed", "true");
    view.expect_pane("data-folded", "false");
}

fn one_expand_click() {
    let view = View::open(&seed_with(vec![
        theme_tokens(Some("claude")),
        icon_set(None),
    ]));
    view.expect_visible("workflow-agent-terminal");
    view.click("workflow-agent-pane-collapse");
    view.expect_pane("data-collapsed", "true");
    view.expect_pane("data-folded", "false");

    // Now the strip has both reasons.
    view.pick_icon_set();
    view.expect_pane("data-collapsed", "true");
    view.expect_pane("data-folded", "true");
    assert_eq!(view.is_collapsed_by_user(), true);

    view.click("workflow-agent-pane-expand");
    view.expect_pane("data-collapsed", "false");
    view.expect_pane("data-agent-state", "starts-on-request");
    let notice = view.by_id("workflow-agent-plan-saved");
    expect(&notice.get_by_role(&Role::of("heading"))).to_have_text(UNSEEN_PLAN);
    assert_eq!(view.is_collapsed_by_user(), false);
}

/// Without a setting the pane never asks the core, so it has to see by itself that no agent knows this plan.
fn unseen_plan_none_chosen() {
    let seed = without_choice(seed_with(vec![theme_tokens(None)]));
    let view = View::open_with_agent_list(&seed);
    view.expect_pane("data-folded", "true");
    settle_frames(&view.page, 5);
    assert_eq!(view.open_count(), 0);
    view.expect_none("workflow-agent-terminal");
    let agents = view.agent_sessions();
    assert!(agents.is_empty(), "{agents:?}");

    // It must not promise a start for the moment when Settings close.
    view.click("workflow-agent-pane-expand");
    view.expect_pane("data-collapsed", "false");
    let setup = view.by_id("workflow-agent-setup");
    expect(&setup).to_have_attribute("data-setting", "needed");
    expect(&setup).to_contain_text("It plans your workflows, and starts when you ask for changes.");
    expect(&setup).not().to_contain_text("close Settings");
    view.expect_none("workflow-agent-plan-saved");

    // The choice is made while Settings are open, so the pane still asks nothing.
    view.open_settings_from_pane();
    view.choose_agent(&chosen_agent());
    view.expect_visible("workflow-agent-plan-saved");
    view.expect_none("workflow-agent-setup");
    assert_eq!(view.open_count(), 0);

    // Now it asks, and hears that no agent starts until the user wants changes.
    view.close_settings();
    poll(|| view.open_count()).until(|count| *count >= 1);
    view.expect_visible("workflow-agent-plan-saved");
    view.expect_enabled("workflow-agent-ask-for-changes");
    view.expect_pane("data-agent-state", "starts-on-request");
    view.expect_none("workflow-agent-terminal");
    let agents = view.agent_sessions();
    assert!(agents.is_empty(), "{agents:?}");
}

/// With Settings open the pane once said that the agent starts when they close, and then nothing started.
fn unseen_plan_and_settings() {
    let view = View::open_with_agent_list(&seed_with(vec![theme_tokens(None)]));
    view.expect_pane("data-folded", "true");
    view.click("workflow-agent-pane-expand");
    view.expect_visible("workflow-agent-plan-saved");
    poll(|| view.open_count()).to_be(1);

    view.open_settings_from_title_bar();
    let are_settings_open = || {
        view.page
            .evaluate("() => window.__zustandStores.config.getState().settingsOpen")
    };
    poll(are_settings_open).to_be(true);
    view.expect_pane("data-collapsed", "false");
    view.expect_pane("data-agent-state", "starts-on-request");
    view.expect_visible("workflow-agent-plan-saved");
    view.expect_enabled("workflow-agent-ask-for-changes");
    view.expect_none("workflow-agent-setup");
    for words in [
        "Workflow agent chosen",
        "It starts when you close Settings.",
    ] {
        expect(&view.pane()).not().to_contain_text(words);
    }

    view.close_settings();
    view.expect_visible("workflow-agent-plan-saved");
    view.expect_none("workflow-agent-terminal");
    let agents = view.agent_sessions();
    assert!(agents.is_empty(), "{agents:?}");
}

fn conversation() {
    let view = View::open(&seed());
    agent_session(&view.page);
    // The page reads the workflow again, which has a conversation by now.
    view.tell_change();
    let button = view.by_id("workflow-agent-conversation");
    expect(&button).to_be_enabled();
    button.click();
    view.expect_visible("conversation-window");
}

fn wider() {
    let view = View::open(&seed());
    view.expect_pane("data-floating", "false");
    let before = view.width();
    view.drag_edge_without_error(120.0);
    poll(|| view.saved_width()).until(|width| width.is_some_and(|width| width > before + 100.0));
    let after = view.width();
    assert!(after > before + 100.0, "{before} became {after}");
}

fn refused_width() {
    let view = View::open(&seed());
    view.expect_pane("data-floating", "false");
    let before = view.width();
    let errors_before = page_errors();
    // The core refuses the first save of a width, as it does when it cannot write its file. A rejection that nobody catches is an event of
    // its own, and not among the errors of the window.
    view.page.evaluate(
        "() => {
          window.__unhandledRejections = [];
          window.__refusedWidths = [];
          window.addEventListener('unhandledrejection', (event) => {
            window.__unhandledRejections.push(String(event.reason));
          });
          const set = window.electronAPI.config.set;
          window.electronAPI.config.set = async (partial) => {
            const width = partial.workflows?.agentPaneWidth;
            if (width !== undefined && window.__refusedWidths.length === 0) {
              window.__refusedWidths.push(width);
              throw new Error('The settings file is read only');
            }
            return set(partial);
          };
        }",
    );
    let refused = || -> Vec<f64> { view.page.read("() => window.__refusedWidths", ()) };

    view.drag_edge_without_error(120.0);
    poll(|| refused().len()).to_be(1);
    let width = refused()[0];
    assert!(width > before + 100.0, "{before} became {width}");
    // Nothing was saved, so the pane goes back.
    poll(|| (view.width() - before).abs() <= 1.0).to_be(true);
    assert_eq!(view.saved_width(), None);
    // The page tells of a rejection only after the frame in which it happened.
    settle_frames(&view.page, 2);
    let rejections: Vec<String> = view.page.read("() => window.__unhandledRejections", ());
    assert_eq!(rejections, Vec::<String>::new());
    assert_eq!(page_errors(), errors_before);
}

fn drag_during_save() {
    let view = View::open(&seed());
    view.expect_pane("data-floating", "false");
    let start = view.width();
    // By how much the pane misses a width. A pixel is nothing.
    let missed = |wanted: f64| Some(view.width() - wanted).filter(|by| by.abs() > 1.0);
    view.hold_width_saves();

    view.drag_edge_without_error(100.0);
    poll(|| view.held_widths().len()).to_be(1);
    let first = view.held_widths()[0];
    assert!(
        (first - (start + 100.0)).abs() <= 1.0,
        "{start} became {first}"
    );
    poll(|| missed(start + 100.0)).to_be(None::<f64>);
    assert_eq!(view.known_width(), None);

    // Nothing is saved yet. A drag from the saved width would begin at the usual one, and the pane would shrink.
    settle_frames(&view.page, 2);
    view.drag_edge_without_error(10.0);
    poll(|| view.held_widths().len()).to_be(2);
    let second = view.held_widths()[1];
    assert!(
        (second - (start + 110.0)).abs() <= 1.0,
        "{start} became {second}"
    );
    poll(|| missed(start + 110.0)).to_be(None::<f64>);

    // The first save lands while the second one waits. Three frames are more than the pane would need to go back.
    view.release_width_save(0);
    poll(|| view.known_width()).to_be(Some(first));
    settle_frames(&view.page, 3);
    assert_eq!(missed(start + 110.0), None);

    // Now the saved width is the one on the screen.
    view.release_width_save(1);
    poll(|| view.known_width()).to_be(Some(second));
    settle_frames(&view.page, 3);
    assert_eq!(missed(start + 110.0), None);
    assert_eq!(view.saved_width(), Some(second));
}

fn widest() {
    let view = View::open(&seed());
    view.expect_pane("data-floating", "false");
    view.drag_edge_without_error(700.0);
    poll(|| view.saved_width()).until(Option::is_some);
    view.expect_pane("data-floating", "false");
    // Beside a docked pane the canvas keeps 400 pixels.
    let canvas = view.canvas_width();
    assert!(canvas >= 399.0, "{canvas}");
    expect(&view.by_id("workflow-inspector")).to_be_in_viewport_by(1.0);
}

/// The library of the canvas warns when it has no width. A docked pane once took all of it, for the one frame before the page saw that the
/// window was narrow.
fn narrower_window() {
    let view = View::open(&seed());
    view.expect_pane("data-floating", "false");
    let lines_before = console_lines().len();
    view.page.set_viewport_size(900, 600);
    view.expect_pane("data-floating", "true");
    settle_frames(&view.page, 2);
    let warnings: Vec<String> = console_lines()
        .into_iter()
        .skip(lines_before)
        .map(|(_, line)| line)
        .filter(|line| line.contains("parent container needs a width"))
        .collect();
    assert_eq!(warnings, Vec::<String>::new());
}

fn narrow_window() {
    let view = View::open(&WorkflowSeed {
        size: Some((1100, 950)),
        ..seed()
    });
    view.expect_pane("data-floating", "true");
    view.expect_visible("workflow-agent-terminal");
    let canvas = view.canvas_width();
    assert!(canvas > 200.0, "{canvas}");
}
