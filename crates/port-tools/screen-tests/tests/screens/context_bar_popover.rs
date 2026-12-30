//! The model and the effort in the bar of the terminal panel are buttons. Each opens a list, and a choice there changes the task at once
//! and is sent to the core. The core can refuse it, before or after it was saved.
use serde::Deserialize;
use serde_json::{Value, json};

use crate::app::WINDOW;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, pattern};
use crate::one_agent::{OneAgent, TASK, context_bar, update_usage, usage};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "ContextBar model/effort popover > clicking model pill opens popover with discovered options and current value checked",
        lists_the_models,
    ),
    (
        "ContextBar model/effort popover > picking a different model fires IPC and updates pill optimistically",
        picks_a_model,
    ),
    (
        "ContextBar model/effort popover > picking an effort level fires IPC with the effort field",
        picks_an_effort,
    ),
    (
        "ContextBar model/effort popover > \"Use column default\" sends null to clear the per-task override (only when the column has a default)",
        back_to_the_column,
    ),
    (
        "ContextBar model/effort popover > hides \"Use column default\" row when the column has no override (Auto)",
        column_without_a_model,
    ),
    (
        "ContextBar model/effort popover > Escape closes the popover",
        closes_by_escape,
    ),
    (
        "ContextBar model/effort popover > clicking outside closes the popover",
        closes_by_a_click_outside,
    ),
    (
        "ContextBar model/effort popover > pre-persist failure rolls back optimistic update and shows a \"Couldn't apply\" toast",
        refused_before_it_was_saved,
    ),
    (
        "ContextBar model/effort popover > post-persist failure keeps optimistic update and shows a \"Model change saved\" toast",
        failed_after_it_was_saved,
    ),
    (
        "ContextBar model/effort popover - default-agent task > picker is interactive for a task whose agent is null (resolves via agentFallback)",
        task_without_an_agent,
    ),
    (
        "ContextBar model/effort popover - capability gating > hides triggers when adapter capabilities have no models or effort levels",
        nothing_to_choose,
    ),
    (
        "ContextBar model popover - grouped suffixed models > groups variants onto one humanized row, demotes the superseded generation and the dated pin, and selections send exact suffixed strings",
        groups_the_models,
    ),
    (
        "ContextBar model popover - short window > caps itself to the room above the trigger and scrolls inside",
        short_window,
    ),
]);

const OPUS: (&str, &str) = ("opus", "Opus 4.7 (1M context)");
/// Pixels that rounding may take, which is not the same on each system.
const ROUNDING: f64 = 2.0;

/// The app with an agent that has said which model it runs.
struct Bar {
    page: Page,
    /// The buttons in the bar, and the list of the first.
    model: Locator,
    effort: Locator,
    models: Locator,
}

impl Bar {
    /// `model` is its id and its name.
    #[track_caller]
    fn open(agent: &OneAgent, model: (&str, &str), effort: &str) -> Self {
        let page = agent.launch();
        let bar = Self {
            model: page.get_by_test_id("context-bar-model-trigger"),
            effort: page.get_by_test_id("context-bar-effort-trigger"),
            models: page.get_by_test_id("context-bar-model-popover"),
            page,
        };
        bar.say(model, effort);
        bar
    }

    #[track_caller]
    fn with_opus() -> Self {
        let bar = Self::open(&OneAgent::default(), OPUS, "xhigh");
        expect_no_list(&bar.page);
        bar
    }

    #[track_caller]
    fn say(&self, (id, name): (&str, &str), effort: &str) {
        let model = json!({ "id": id, "displayName": name, "effort": effort });
        update_usage(&self.page, &usage(&model));
    }

    /// A row in the list of models.
    fn option(&self, id: &str) -> Locator {
        self.page
            .get_by_test_id(&format!("context-bar-model-popover-option-{id}"))
    }

    /// All that the page asked of the core so far.
    #[track_caller]
    fn sent(&self) -> Value {
        self.page
            .evaluate("() => window.__mockSetRuntimeOverrideCalls")
    }

    /// The model that was chosen for the task, as the board has it.
    #[track_caller]
    fn chosen_model(&self) -> Value {
        self.page.evaluate_with(
            "(id) => window.__zustandStores.board.getState().tasks.find((task) => task.id === id)?.model_override ?? null",
            TASK,
        )
    }

    /// `list` is `tasks` or `swimlanes`.
    #[track_caller]
    fn set_model_of(&self, list: &str, model: &str) {
        self.page.evaluate_with(
            "([taskId, list, model]) => {
              window.__zustandStores.board.setState((board) => {
                const task = board.tasks.find((one) => one.id === taskId);
                const id = list === 'tasks' ? taskId : task?.swimlane_id;
                return { [list]: board[list].map((one) => (one.id === id ? { ...one, model_override: model } : one)) };
              });
            }",
            [TASK, list, model],
        );
    }

    /// Chooses Sonnet, and the core answers that it failed for this reason.
    #[track_caller]
    fn pick_sonnet_and_fail(&self, reason: &str) {
        self.page.evaluate_with(
            "(reason) => { window.__mockSetRuntimeOverrideResult = () => ({ ok: false, reason }); }",
            reason,
        );
        expect(&self.model).to_be_visible();
        self.model.click();
        expect(&self.models).to_be_visible();
        self.option("sonnet").click();
        expect(&self.models).to_have_count(0);
    }

    #[track_caller]
    fn expect_toast(&self, title: &str, body: &str) {
        let its_title = self.page.get_by_test_id("toast-title").having_text(title);
        let toast = self.page.get_by_test_id("toast").having(&its_title);
        expect(&toast).to_be_visible();
        expect(&toast.get_by_test_id("toast-body")).to_have_text(body);
    }
}

/// Neither list opens by itself.
#[track_caller]
fn expect_no_list(page: &Page) {
    expect(&page.get_by_test_id("context-bar-model-popover")).to_have_count(0);
    expect(&page.get_by_test_id("context-bar-effort-popover")).to_have_count(0);
}

/// Makes the window so low that this much room is left above a button of the bar, and waits until the button is there. The panel is too
/// high for the window at first, and a click on a button that moves can miss it.
#[track_caller]
pub fn leave_room_above(button: &Locator, room: f64) {
    let (width, height) = WINDOW;
    let from_bottom = f64::from(height) - button.bounding_box().y;
    button
        .page()
        .set_viewport_size(width, (from_bottom + room).round() as u32);
    poll(|| {
        let area = button.try_bounding_box();
        area.map_or(f64::INFINITY, |area| (area.y - room).abs())
    })
    .until(|apart| *apart <= ROUNDING);
}

fn lists_the_models() {
    let page = OneAgent::default().launch();
    expect(&context_bar(&page)).timeout(10_000).to_be_visible();
    let model = json!({ "id": OPUS.0, "displayName": OPUS.1, "effort": "xhigh" });
    update_usage(&page, &usage(&model));
    expect_no_list(&page);

    let button = page.get_by_test_id("context-bar-model-trigger");
    expect(&button).to_be_visible();
    button.click();
    let models = page.get_by_test_id("context-bar-model-popover");
    expect(&models).to_be_visible();
    for name in ["opus", "sonnet", "haiku"] {
        expect(&models).to_contain_text(name);
    }
    // Without a group of the latest models the list has its heading.
    expect(&models.get_by_text_exactly("Model")).to_have_count(1);
}

fn picks_a_model() {
    let bar = Bar::with_opus();
    expect(&bar.model).to_be_visible();
    bar.model.click();
    bar.option("sonnet").click();
    expect(&bar.models).to_have_count(0);
    assert_eq!(bar.sent(), json!([{ "taskId": TASK, "model": "sonnet" }]));
    assert_eq!(bar.chosen_model(), json!("sonnet"));
}

fn picks_an_effort() {
    let bar = Bar::with_opus();
    expect(&bar.effort).to_be_visible();
    bar.effort.click();
    let efforts = bar.page.get_by_test_id("context-bar-effort-popover");
    expect(&efforts).to_be_visible();
    bar.page
        .get_by_test_id("context-bar-effort-popover-option-medium")
        .click();
    expect(&efforts).to_have_count(0);
    assert_eq!(bar.sent(), json!([{ "taskId": TASK, "effort": "medium" }]));
}

fn back_to_the_column() {
    let bar = Bar::open(&OneAgent::default(), ("sonnet", "Sonnet"), "high");
    expect_no_list(&bar.page);
    bar.set_model_of("tasks", "sonnet");
    // Without a model of the column the row is not there.
    bar.set_model_of("swimlanes", "opus");
    bar.model.click();
    bar.option("clear").click();
    assert_eq!(bar.sent(), json!([{ "taskId": TASK, "model": null }]));
}

/// A click on the row would change nothing that one can see, so there is none.
fn column_without_a_model() {
    let bar = Bar::with_opus();
    bar.model.click();
    expect(&bar.models).to_be_visible();
    expect(&bar.option("clear")).to_have_count(0);
}

fn closes_by_escape() {
    let bar = Bar::with_opus();
    bar.model.click();
    expect(&bar.models).to_be_visible();
    bar.page.press("Escape");
    expect(&bar.models).to_have_count(0);
}

fn closes_by_a_click_outside() {
    let bar = Bar::with_opus();
    bar.model.click();
    expect(&bar.models).to_be_visible();
    bar.page.mouse_click(10.0, 10.0);
    expect(&bar.models).to_have_count(0);
}

fn refused_before_it_was_saved() {
    let bar = Bar::with_opus();
    assert_eq!(bar.chosen_model(), Value::Null);
    bar.pick_sonnet_and_fail("task not found");
    bar.expect_toast("Couldn't apply model or effort", "Task not found.");
    // Nothing was saved, so the task has its old model again.
    poll(|| bar.chosen_model())
        .timeout(3_000)
        .to_be(Value::Null);
}

fn failed_after_it_was_saved() {
    let bar = Bar::with_opus();
    bar.pick_sonnet_and_fail("suspend failed: PTY already exited");
    bar.expect_toast(
        "Model change saved",
        "The running agent picks it up the next time it resumes.",
    );
    poll(|| bar.chosen_model()).timeout(3_000).to_be("sonnet");
}

/// The agent of the project stands in for that of the task.
fn task_without_an_agent() {
    let agent = OneAgent {
        task: json!({ "agent": null }),
        ..OneAgent::default()
    };
    let bar = Bar::open(&agent, ("opus", "Opus 4.8 (1M context)"), "xhigh");
    expect(&bar.model).to_be_visible();
    expect(&bar.effort).to_be_visible();
    bar.model.click();
    bar.option("sonnet").click();
    assert_eq!(bar.sent(), json!([{ "taskId": TASK, "model": "sonnet" }]));
}

/// An agent whose program says that it can do this.
fn agent_that_can(capabilities: &Value) -> OneAgent {
    let agents = json!({ "claude": { "capabilities": capabilities } });
    OneAgent {
        before: format!("window.__mockAgentListOverrides = {agents};"),
        ..OneAgent::default()
    }
}

fn nothing_to_choose() {
    let agent = agent_that_can(&json!({
        "effortLevels": [], "supportsModelOverride": false, "models": [],
    }));
    let bar = Bar::open(&agent, OPUS, "xhigh");
    let whole = context_bar(&bar.page);
    poll(|| whole.text_content()).until(|text| text.contains("Opus 4.7"));
    expect(&bar.model).to_have_count(0);
    expect(&bar.effort).to_have_count(0);
}

/// A model has several ids: a short one, one for the large context and one with a date. The list has one row for each model, and the
/// older ones are behind a button. What is sent is always the whole id.
fn groups_the_models() {
    const DATED: &str = "claude-haiku-4-5-20251001";
    const LARGE: &str = "claude-opus-4-8[1m]";
    let agent = agent_that_can(&json!({
        "effortLevels": ["low", "medium", "high", "xhigh", "max"],
        "supportsModelOverride": true,
        "models": ["claude-haiku-4-5", DATED, "claude-opus-4-7", "claude-opus-4-8", LARGE],
        "modelDisplayNames": {
            "claude-haiku-4-5": "Haiku 4.5",
            DATED: "Haiku 4.5",
            "claude-opus-4-7": "Opus 4.7",
            "claude-opus-4-8": "Opus 4.8",
            LARGE: "Opus 4.8 (1M)",
        },
    }));
    let bar = Bar::open(&agent, (LARGE, "Opus 4.8 (1M context)"), "xhigh");
    expect(&bar.model).to_be_visible();
    bar.model.click();
    expect(&bar.models).to_be_visible();
    let haiku = bar.option("claude-haiku-4-5");
    expect(&haiku).to_be_visible();
    expect(&haiku).to_have_text("Haiku 4.5");
    let opus = bar.option("claude-opus-4-8");
    expect(&opus).to_be_visible();
    expect(&opus).to_contain_text("Opus 4.8");
    let older_opus = bar.option("claude-opus-4-7");
    let dated = bar.option(DATED);
    expect(&bar.option(LARGE)).to_have_count(0);
    expect(&older_opus).to_have_count(0);

    let older = bar
        .page
        .get_by_test_id("context-bar-model-popover-pinned-toggle");
    expect(&older).to_have_text(pattern(r"Older versions \(2\)", ""));
    expect(&dated).to_have_count(0);
    older.click();
    expect(&older_opus).to_be_visible();
    expect(&older_opus).to_have_text("Opus 4.7");
    // The name alone would be that of the row above.
    expect(&dated).to_have_text("Haiku 4.5 · 2025-10-01");

    dated.click();
    expect(&bar.models).to_have_count(0);
    let first = json!({ "taskId": TASK, "model": DATED });
    assert_eq!(bar.sent(), json!([first]));
    // The large context is a small button in the row of its model.
    bar.model.click();
    bar.option(&format!("1m-{LARGE}")).click();
    expect(&bar.models).to_have_count(0);
    let second = json!({ "taskId": TASK, "model": LARGE });
    assert_eq!(bar.sent(), json!([first, second]));

    // The row of the column names its model as the other rows do, and its tip has the id.
    expect(&bar.models).to_have_count(0);
    bar.set_model_of("swimlanes", "claude-opus-4-8");
    bar.model.click();
    let clear = bar.option("clear");
    expect(&clear).to_have_text("Use column default (Opus 4.8)");
    expect(&clear).to_have_accessible_description("claude-opus-4-8");
    bar.model.click();
    expect(&bar.models).to_have_count(0);

    // The check mark is at what the user chose, not at what runs. So an old model that only runs leaves the older ones closed.
    bar.set_model_of("tasks", LARGE);
    bar.say((DATED, "Haiku 4.5"), "high");
    bar.model.click();
    expect(&opus).to_be_visible();
    expect(&dated).to_have_count(0);
    bar.model.click();
    expect(&bar.models).to_have_count(0);

    // One that was chosen opens them, or its check mark would be hidden.
    bar.set_model_of("tasks", "claude-opus-4-7");
    bar.model.click();
    expect(&older_opus).to_be_visible();
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Geometry {
    list_top: f64,
    list_bottom: f64,
    /// Its height without the scale of an animation.
    list_height: f64,
    button_top: f64,
    scroll_height: f64,
    client_height: f64,
    /// The height that the list was told it can have.
    available: f64,
}

fn short_window() {
    // The list is never higher than the first, and the second is what lies between it, the button and the edge of the window.
    const HIGHEST: f64 = 340.0;
    const GAPS: f64 = 16.0;
    // None is an older version of another, so each has a row.
    const MODELS: [&str; 12] = [
        "model-alpha",
        "model-bravo",
        "model-charlie",
        "model-delta",
        "model-echo",
        "model-foxtrot",
        "model-golf",
        "model-hotel",
        "model-india",
        "model-juliet",
        "model-kilo",
        "model-lima",
    ];
    let agent = agent_that_can(&json!({
        "effortLevels": ["low", "medium", "high"], "supportsModelOverride": true, "models": MODELS,
    }));
    let bar = Bar::open(&agent, ("model-alpha", "Model Alpha"), "high");
    expect(&bar.model).to_be_visible();
    leave_room_above(&bar.model, 200.0);

    bar.model.click();
    expect(&bar.models).timeout(3_000).to_be_visible();
    let rows = bar
        .models
        .locator(r#"[data-testid^="context-bar-model-popover-option-"]"#);
    expect(&rows).to_have_count(MODELS.len());
    // The list grows as it opens.
    bar.models.evaluate(
        "async (list) => { await Promise.allSettled(list.getAnimations().map((animation) => animation.finished)); }",
    );

    let button = r#"[data-testid="context-bar-model-trigger"]"#;
    let geometry = bar.models.evaluate_with(
        "(list, button) => {
          const area = list.getBoundingClientRect();
          return {
            listTop: area.top,
            listBottom: area.bottom,
            listHeight: list.offsetHeight,
            buttonTop: document.querySelector(button).getBoundingClientRect().top,
            scrollHeight: list.scrollHeight,
            clientHeight: list.clientHeight,
            available: parseFloat(getComputedStyle(list).getPropertyValue('--popover-available-height')),
          };
        }",
        button,
    );
    let geometry: Geometry = serde_json::from_value(geometry).expect("all of them are numbers");

    // There is less room than the list may have, and less than it needs. Else the rest would say nothing.
    assert!(geometry.available > 0.0);
    assert!(geometry.available < HIGHEST - GAPS);
    assert!(geometry.scroll_height > geometry.available);

    assert!(geometry.list_bottom <= geometry.button_top + ROUNDING);
    assert!(geometry.list_top >= -ROUNDING);
    assert!(geometry.list_height <= geometry.available + ROUNDING);
    assert!(geometry.scroll_height > geometry.client_height);
}
