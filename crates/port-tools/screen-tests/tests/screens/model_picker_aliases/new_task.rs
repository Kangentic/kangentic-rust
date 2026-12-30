//! The field for a model in the dialog for a new task, and each way to leave it.
use serde_json::{Value, json};

use super::{
    ModelField, OPUS_TARGET, PLAIN_ROWS, SONNET_TARGET, aliases_without_models,
    claude_with_aliases, project_with, project_with_aliases, set_agents,
};
use crate::app::{create_project, launch_page, run_id};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, pattern};
use crate::page::Page;
use crate::steps::set_timeout;

/// The dialog for a new task, with its part Advanced open.
struct NewTask {
    page: Page,
    title: Locator,
    model: ModelField,
}

impl NewTask {
    #[track_caller]
    fn open(page: Page) -> Self {
        page.locator(r#"[data-swimlane-name="To Do"]"#)
            .locator("text=Add task")
            .click();
        let title = page.locator(r#"input[placeholder="Task title"]"#);
        title.wait_visible(30_000);
        page.get_by_test_id("task-advanced-toggle").click();
        let model = ModelField::new(&page, "task-model-override");
        Self { page, title, model }
    }

    #[track_caller]
    fn with_aliases() -> Self {
        Self::open(project_with_aliases())
    }

    /// With this typed as the model, and stored as it was typed.
    #[track_caller]
    fn with_typed(model: &str) -> Self {
        let dialog = Self::with_aliases();
        dialog.type_model(model);
        dialog
    }

    #[track_caller]
    fn type_model(&self, model: &str) {
        self.model.input.fill(model);
        self.model.expect_description("");
    }

    /// Enter closes the menu and makes the task, with one key.
    #[track_caller]
    fn type_and_enter(&self, title: &str, model: &str) {
        self.title.fill(title);
        self.model.input.fill(model);
        self.model.input.press("Enter");
        self.title.wait_hidden(3_000);
    }

    /// Whether the focus is on something, and that is not in the field. The buttons beside the input belong to the field.
    #[track_caller]
    fn is_focus_outside(&self) -> Value {
        self.model.input.evaluate(
            "(input) => {
              const field = input.parentElement?.parentElement ?? input;
              const active = document.activeElement;
              return active !== null && !field.contains(active);
            }",
        )
    }

    /// Closes the dialog, which asks first. A tip that came with the focus takes the first Escape, and an open menu the next.
    #[track_caller]
    fn discard(&self) {
        let tip = self.page.locator("[data-tooltip]");
        if tip.count() == 1 && tip.is_visible() {
            self.page.press("Escape");
            tip.first().wait_hidden(5_000);
        }
        let chevron = self
            .page
            .locator(r#"button[aria-label="Close dropdown"]"#)
            .first();
        if chevron.is_visible() {
            self.page.press("Escape");
            chevron.wait_hidden(2_000);
        }
        self.page.press("Escape");
        self.page.locator(r#"button:has-text("Discard")"#).click();
        self.title.wait_hidden(2_000);
    }
}

/// The model that the task with this title was made with.
#[track_caller]
fn model_of(page: &Page, title: &str) -> Value {
    page.evaluate_with(
        "async (title) => {
          const tasks = await window.electronAPI.tasks.list();
          return tasks.find((task) => task.title === title)?.model_override ?? null;
        }",
        title,
    )
}

pub fn latest_group() {
    let dialog = NewTask::with_aliases();
    let model = &dialog.model;
    model.input.click();
    model.expect_latest_group();
    // An alias stands for a family and for no size of its memory.
    expect(
        &model
            .menu
            .locator("[data-model-alias-group] [data-model-1m]"),
    )
    .to_have_count(0);

    // Haiku has no alias. A version that one covers is folded away, and nothing is there twice.
    expect(&model.menu.locator(PLAIN_ROWS)).to_have_texts(&["Haiku 4.5"]);
    model.expect_folded_versions();
    model.versions().click();
    expect(&model.version("claude-opus-5-5")).to_be_visible();
    expect(&model.version("claude-sonnet-5-5")).to_be_visible();
    expect(
        &model
            .menu
            .locator(r#"[data-model-1m][data-model-id="claude-opus-5-5[1m]"]"#),
    )
    .to_have_count(1);
    expect(&model.version("sonnet")).to_have_count(0);
    expect(&model.version("sonnet[1m]")).to_have_text(pattern(r"Sonnet \(1M\)", ""));
    dialog.discard();
}

pub fn picked_alias() {
    let dialog = NewTask::with_aliases();
    dialog.title.fill("Alias Task");
    dialog.model.input.click();
    dialog
        .page
        .locator(r#"button[data-model-alias="sonnet"]"#)
        .click();
    expect(&dialog.model.input).to_have_value("Sonnet");
    dialog.model.expect_description(SONNET_TARGET);

    dialog
        .page
        .locator(r#"button[type="submit"]:has-text("Create")"#)
        .click();
    dialog.title.wait_hidden(3_000);
    assert_eq!(model_of(&dialog.page, "Alias Task"), "sonnet");
}

pub fn typed_and_entered() {
    let page = project_with_aliases();
    NewTask::open(page.clone()).type_and_enter("Typed Alias Task", "Opus");
    assert_eq!(model_of(&page, "Typed Alias Task"), "opus");
    // The agent has no such model, so nobody knows how it would spell it.
    NewTask::open(page.clone()).type_and_enter("Unoffered Model Task", "Gemini 2.5");
    assert_eq!(model_of(&page, "Unoffered Model Task"), "Gemini 2.5");
}

/// With keys alone. A click anywhere stores the text in another way.
pub fn shift_tab() {
    let dialog = NewTask::with_aliases();
    dialog.title.fill("Blurred Alias Task");
    dialog.type_model("Opus");
    dialog.page.press("Shift+Tab");
    assert_eq!(dialog.is_focus_outside(), true);
    dialog.model.expect_description(OPUS_TARGET);
    dialog.discard();
}

/// This way goes over the buttons of the field, Clear and the arrow, and only then out of it.
pub fn forward_tab() {
    let dialog = NewTask::with_aliases();
    dialog.title.fill("Tabbed Alias Task");
    dialog.type_model("Opus");
    let is_inside = || {
        dialog.model.input.evaluate(
            "(input) => {
              const field = input.parentElement?.parentElement ?? input;
              return document.activeElement !== null && field.contains(document.activeElement);
            }",
        )
    };
    for _ in 0..3 {
        if is_inside() != true {
            break;
        }
        dialog.page.press("Tab");
    }
    assert_eq!(is_inside(), false);
    dialog.model.expect_description(OPUS_TARGET);
    dialog.discard();
}

/// A real click would move the focus too, and that alone stores the text. This press moves nothing.
pub fn press_outside() {
    let dialog = NewTask::with_aliases();
    let model = &dialog.model;
    dialog.title.fill("Outside Press Task");
    model.input.fill("Opus");
    expect(&model.menu).to_be_visible();
    model.expect_description("");

    dialog.title.dispatch_event("mousedown", &json!({}));
    expect(&model.menu).timeout(3_000).to_be_hidden();
    model.expect_description(OPUS_TARGET);
    expect(&model.input).to_be_focused();
    dialog.discard();
}

pub fn older_version() {
    let dialog = NewTask::with_aliases();
    let model = &dialog.model;
    model.input.click();
    model.versions().click();
    model.version("claude-sonnet-5").click();
    expect(&model.input).to_have_value("Sonnet 5");
    model.expect_description("");

    model.input.click();
    expect(&model.version("claude-sonnet-5")).to_be_visible();
    expect(&model.menu.locator("[data-model-newer]")).to_have_text("Sonnet 5.5 available");
    dialog.discard();
}

pub fn query_of_a_version() {
    let dialog = NewTask::with_aliases();
    let model = &dialog.model;
    model.input.fill("4.8");
    expect(&model.version("claude-opus-4-8")).to_be_visible();
    expect(&model.versions()).to_have_count(0);
    expect(&model.aliases()).to_have_count(0);
    dialog.discard();
}

/// The focus stays in the input, so nothing but Escape can store the text.
pub fn escape() {
    let dialog = NewTask::with_aliases();
    let model = &dialog.model;
    model.input.fill("Opus");
    expect(&model.menu).to_be_visible();
    model.expect_description("");
    dialog.page.press("Escape");
    expect(&model.menu).timeout(3_000).to_be_hidden();
    model.expect_description(OPUS_TARGET);
    // The first one closes only the menu.
    expect(&dialog.title).to_be_visible();
}

/// The focus goes to the arrow, which is still in the field, so nothing but this click can store the text.
pub fn chevron() {
    let model = NewTask::with_typed("Opus").model;
    model.button("Close dropdown").click();
    expect(&model.menu).timeout(3_000).to_be_hidden();
    model.expect_description(OPUS_TARGET);
}

/// "Sonnet" is the name of an alias. Were it kept after the pick, it would take the place of the picked version.
pub fn pick_after_typing() {
    let dialog = NewTask::with_typed("Sonnet");
    let model = &dialog.model;
    model.versions().click();
    model.version("claude-sonnet-5").click();
    expect(&model.menu).timeout(3_000).to_be_hidden();
    expect(&model.input).to_have_value("Sonnet 5");
    model.expect_description("");

    model.input.click();
    expect(&model.menu).to_be_visible();
    dialog.page.press("Shift+Tab");
    assert_eq!(dialog.is_focus_outside(), true);
    expect(&model.input).to_have_value("Sonnet 5");
    model.expect_description("");
}

/// No other case has a stored alias under an open menu.
pub fn reopened_menu() {
    let dialog = NewTask::with_aliases();
    let model = &dialog.model;
    model.input.click();
    dialog
        .page
        .locator(r#"button[data-model-alias="opus"]"#)
        .click();
    expect(&model.menu).timeout(3_000).to_be_hidden();
    expect(&model.input).to_have_value("Opus");
    model.expect_description(OPUS_TARGET);

    model.button("Open dropdown").click();
    expect(&model.menu).to_be_visible();
    expect(&model.input).to_have_value("Opus");
    model.expect_description(OPUS_TARGET);
    // The description could also have come only once the menu was closed again.
    expect(&model.menu).to_be_visible();
}

pub fn clear_after_typing() {
    let dialog = NewTask::with_aliases();
    let model = &dialog.model;
    model.input.fill("Opus");
    model.button("Clear").click();
    expect(&model.input).to_have_value("");
    dialog.page.press("Shift+Tab");
    assert_eq!(dialog.is_focus_outside(), true);
    expect(&model.input).to_have_value("");
    model.expect_description("");
}

/// The spelling comes from the names that the agent reports. An id of this one keeps its point, as none of Claude does.
pub fn names_of_another_agent() {
    set_timeout(30_000);
    let page = launch_page();
    // The next project has this agent, so nobody has to pick it in the dialog.
    page.evaluate("() => { window.__mockDefaultAgentOverride = 'cursor'; }");
    create_project(&page, &format!("CursorLikeModels {}", run_id()));
    set_agents(
        &page,
        &json!({ "cursor": {
            "found": true,
            "path": "/usr/bin/cursor-agent",
            "capabilities": {
                "effortLevels": [],
                "supportsModelOverride": true,
                "models": ["gpt-5.5", "gpt-5.5-mini"],
                "modelDisplayNames": { "gpt-5.5": "GPT 5.5", "gpt-5.5-mini": "GPT 5.5 Mini" },
            },
        } }),
    );
    NewTask::open(page.clone()).type_and_enter("Cursor Like Task", "GPT 5.5");
    assert_eq!(model_of(&page, "Cursor Like Task"), "gpt-5.5");
    NewTask::open(page.clone()).type_and_enter("Cursor Unoffered Task", "Gpt 4");
    assert_eq!(model_of(&page, "Cursor Unoffered Task"), "Gpt 4");
}

pub fn no_model_list() {
    let model = NewTask::open(project_with(&aliases_without_models())).model;
    let chevron = model.button("Open dropdown");
    expect(&chevron).to_be_visible();
    chevron.click();
    expect(&model.menu).to_be_visible();
    model.expect_latest_group();
    expect(&model.menu.locator(PLAIN_ROWS)).to_have_count(0);
    expect(&model.versions()).to_have_count(0);
}

/// Somebody who never used the agent has no list. The page asks for it again when the field gets the focus, and then finds one.
pub fn rescan() {
    let page = project_with(&json!({ "claude": { "capabilities": {
        "effortLevels": ["low", "high"], "supportsModelOverride": true,
    } } }));
    page.evaluate_with(
        "(listThatLands) => {
          const realList = window.electronAPI.agents.list;
          window.__forcedAgentLists = 0;
          window.electronAPI.agents.list = (forceRefresh, ...rest) => {
            if (forceRefresh) {
              window.__forcedAgentLists += 1;
              window.__mockAgentListOverrides = listThatLands;
            }
            return realList(forceRefresh, ...rest);
          };
        }",
        claude_with_aliases(),
    );

    let dialog = NewTask::open(page);
    let model = &dialog.model;
    let chevron = model.button("Open dropdown");
    expect(&model.input).to_be_visible();
    expect(&chevron).to_have_count(0);
    model.input.focus();
    poll(|| dialog.page.evaluate("() => window.__forcedAgentLists")).to_be(1);
    expect(&chevron).to_be_visible();
    // Somebody may be typing, so no menu opens by itself.
    expect(&model.menu).to_have_count(0);

    chevron.click();
    expect(&model.aliases()).to_have_count(3);
}
