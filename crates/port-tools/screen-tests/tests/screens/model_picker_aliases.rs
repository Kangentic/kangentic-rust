//! Names such as `opus`, which an agent keeps for the newest version of a family, in each place where a model is picked.
//!
//! Each list begins with the group Latest: a row for each such name, with the version that it runs today. A version that no name covers
//! stays below it, and all others are folded into one section. What somebody types is stored in the spelling of the agent, however the
//! field is left. Without this a fixed old version is stored for "Opus", or a text that the agent refuses.
use serde_json::{Value, json};

use crate::app::{create_project, launch_page, run_id};
use crate::expect::expect;
use crate::locator::{Find, Locator, pattern};
use crate::page::Page;
use crate::runner::File;
use crate::steps::set_timeout;

mod columns;
mod context_bar;
mod new_task;
mod settings;

pub const FILE: File = File::free(&[
    (
        "Model combobox with floating aliases > leads with the Latest group, keeps an unaliased family on top, and folds every version into one collapsed section",
        new_task::latest_group,
    ),
    (
        "Model combobox with floating aliases > picking an alias stores it, and the closed field reads the family name with its target in the tip",
        new_task::picked_alias,
    ),
    (
        "Model combobox with floating aliases > Enter stores a typed friendly name in the spelling of the CLI, and a name the agent does not offer as typed",
        new_task::typed_and_entered,
    ),
    (
        "Model combobox with floating aliases > a typed friendly name is committed when Shift+Tab moves focus out of the field",
        new_task::shift_tab,
    ),
    (
        "Model combobox with floating aliases > a typed friendly name is committed when forward Tab walks focus out of the field",
        new_task::forward_tab,
    ),
    (
        "Model combobox with floating aliases > a press outside the field commits typed \"Opus\" as the alias while focus stays in the field",
        new_task::press_outside,
    ),
    (
        "Model combobox with floating aliases > a field holding an older version opens with the section expanded and names the newer version",
        new_task::older_version,
    ),
    (
        "Model combobox with floating aliases > a query that matches only a specific version opens the section on its own",
        new_task::query_of_a_version,
    ),
    (
        "Model combobox typed-text commit close paths (New Task, Advanced) > Escape with the menu open commits typed \"Opus\" as the alias",
        new_task::escape,
    ),
    (
        "Model combobox typed-text commit close paths (New Task, Advanced) > closing the menu with the chevron commits typed \"Opus\" as the alias",
        new_task::chevron,
    ),
    (
        "Model combobox typed-text commit close paths (New Task, Advanced) > typing then picking a row keeps the pick when focus later leaves the field",
        new_task::pick_after_typing,
    ),
    (
        "Model combobox typed-text commit close paths (New Task, Advanced) > reopening the menu on a committed alias keeps its target as the field description",
        new_task::reopened_menu,
    ),
    (
        "Model combobox typed-text commit close paths (New Task, Advanced) > typing then clearing leaves the field empty when focus later leaves it",
        new_task::clear_after_typing,
    ),
    (
        "Model combobox typed-text rewrite for an agent with non-Claude names > typed \"GPT 5.5\" is stored as the offered id gpt-5.5, and typed \"Gpt 4\" (not offered) as typed",
        new_task::names_of_another_agent,
    ),
    (
        "Context bar model popover with floating aliases > the task's own alias pick gets the check while the pill shows the live version, and picking an alias sends it",
        context_bar::own_pick,
    ),
    (
        "Context bar model popover with floating aliases > a task following an alias column default checks the footer, which names the family",
        context_bar::column_default,
    ),
    (
        "Context bar model popover with floating aliases > a task following only the project default model checks the footer, not the live row",
        context_bar::project_default,
    ),
    (
        "Context bar model popover with floating aliases > an agent that reports aliases and no model list still gets the model trigger and the alias rows",
        context_bar::no_model_list,
    ),
    (
        "Context bar model popover checkmark for a live alias id > with no override anywhere, a live model id that is an alias id checks that alias row",
        context_bar::live_alias,
    ),
    (
        "Command Terminal model popover > a Command Terminal session never checks the column default footer, even with a project default",
        context_bar::command_terminal,
    ),
    (
        "Model combobox for an agent with aliases and no model list > the chevron and the alias rows are offered even though the model list is empty",
        new_task::no_model_list,
    ),
    (
        "Column Manager overview newer-version mark from discovered models > a saved older pin gets the mark from a newer model only the discovered list knows",
        columns::discovered_version,
    ),
    (
        "Column Manager overview reads saved overrides by the column's own agent > a saved older pin shows its newer-version mark and an alias pin its target in the tip, and a lane on another agent neither",
        columns::saved_pins,
    ),
    (
        "Column Manager overview reads saved overrides by the column's own agent > another column holding the hand-written \"Opus\" adds no row to the model menu, but a custom model does",
        columns::models_of_other_columns,
    ),
    (
        "Column Manager overview reads saved overrides by the column's own agent > a saved model the agent no longer lists stays in its box and through a Save",
        columns::model_no_longer_listed,
    ),
    (
        "Column Manager overview reads saved overrides by the column's own agent > a model list that lands after the Column Manager opened shows the saved model, not Default",
        columns::list_that_lands_late,
    ),
    (
        "Model combobox with no models known > Settings > Agent keeps a model name that is typed in",
        settings::typed_name,
    ),
    (
        "Model combobox with no models known > asks for a rescan on focus with no menu to open, and the list that lands offers the dropdown",
        new_task::rescan,
    ),
    (
        "Settings > Agent default model with floating aliases > the default-model menu leads with the alias rows",
        settings::default_model,
    ),
    (
        "Answer-agent model pickers with floating aliases > Settings > Workflows Automation agent: leads with the Latest group, and picking an alias stores its id",
        settings::automation_picks,
    ),
    (
        "Answer-agent model pickers with floating aliases > Settings > Workflows Workflow agent: leads with the Latest group, and picking an alias stores its id",
        settings::workflow_picks,
    ),
    (
        "Answer-agent model pickers with floating aliases > Settings > Knowledge Graph: leads with the Latest group, and picking an alias stores its id",
        settings::knowledge_picks,
    ),
    (
        "Answer-agent model pickers with floating aliases > Settings > Workflows Automation agent: a stored specific version still reads as itself and opens expanded",
        settings::automation_reads,
    ),
    (
        "Answer-agent model pickers with floating aliases > Settings > Workflows Workflow agent: a stored specific version still reads as itself and opens expanded",
        settings::workflow_reads,
    ),
    (
        "Answer-agent model pickers with floating aliases > Settings > Knowledge Graph: a stored specific version still reads as itself and opens expanded",
        settings::knowledge_reads,
    ),
    (
        "Column Manager overview with floating aliases > an alias cell names its target on hover, and an older pin carries the newer-version mark",
        columns::picked_models,
    ),
]);

const OPUS_TARGET: &str = "Latest Opus, currently Opus 5.5";
const SONNET_TARGET: &str = "Latest Sonnet, currently Sonnet 5.5";
/// The rows that are no alias.
const PLAIN_ROWS: &str = "[data-model-option]:not([data-model-alias])";

/// What Claude reports. Haiku has no alias. `sonnet` is in the list of models too, as an agent that was started with it leaves it there,
/// and `sonnet[1m]` is a choice of its own.
fn claude_with_aliases() -> Value {
    json!({ "claude": { "capabilities": {
        "effortLevels": ["low", "medium", "high", "xhigh", "max"],
        "supportsModelOverride": true,
        "models": [
            "claude-fable-5", "claude-fable-5-1", "claude-haiku-4-5", "claude-opus-4-8", "claude-opus-5-5",
            "claude-opus-5-5[1m]", "claude-sonnet-5", "claude-sonnet-5-5", "sonnet", "sonnet[1m]",
        ],
        "modelDisplayNames": {
            "claude-fable-5": "Fable 5",
            "claude-fable-5-1": "Fable 5.1",
            "claude-haiku-4-5": "Haiku 4.5",
            "claude-opus-4-8": "Opus 4.8",
            "claude-opus-5-5": "Opus 5.5",
            "claude-opus-5-5[1m]": "Opus 5.5 (1M)",
            "claude-sonnet-5": "Sonnet 5",
            "claude-sonnet-5-5": "Sonnet 5.5",
            "opus": "Opus",
            "fable": "Fable",
            "sonnet": "Sonnet",
            "sonnet[1m]": "Sonnet (1M)",
        },
        "modelAliases": [
            { "id": "opus", "resolvesTo": "claude-opus-5-5" },
            { "id": "fable", "resolvesTo": "claude-fable-5-1" },
            { "id": "sonnet", "resolvesTo": "claude-sonnet-5-5" },
        ],
    } } })
}

/// The same aliases, and no version that it could name.
fn aliases_without_models() -> Value {
    let mut agents = claude_with_aliases();
    agents["claude"]["capabilities"]["models"] = json!([]);
    agents
}

/// Has the page ask again which agents there are, and what each can do.
#[track_caller]
fn set_agents(page: &Page, agents: &Value) {
    page.evaluate_with(
        "async (agents) => {
          window.__mockAgentListOverrides = agents;
          await window.__zustandStores?.config.getState().loadAgentList();
        }",
        agents,
    );
}

/// The app with a project, and these agents.
#[track_caller]
fn project_with(agents: &Value) -> Page {
    set_timeout(30_000);
    let page = launch_page();
    create_project(&page, &format!("ModelAliases {}", run_id()));
    set_agents(&page, agents);
    page
}

#[track_caller]
fn project_with_aliases() -> Page {
    project_with(&claude_with_aliases())
}

/// A field for a model, and its menu.
struct ModelField {
    input: Locator,
    menu: Locator,
}

impl ModelField {
    fn new(page: &Page, id: &str) -> Self {
        Self {
            input: page.locator(&format!(r#"input[data-testid="{id}"]"#)),
            menu: page.get_by_test_id(&format!("{id}-menu")),
        }
    }

    /// A button beside the input: `Clear`, `Open dropdown` or `Close dropdown`.
    fn button(&self, label: &str) -> Locator {
        self.input
            .locator("xpath=..")
            .locator(&format!(r#"button[aria-label="{label}"]"#))
    }

    fn aliases(&self) -> Locator {
        self.menu.locator("button[data-model-alias]")
    }

    fn alias(&self, id: &str) -> Locator {
        self.menu
            .locator(&format!(r#"button[data-model-alias="{id}"]"#))
    }

    fn version(&self, id: &str) -> Locator {
        self.menu
            .locator(&format!(r#"[data-model-option][data-model-id="{id}"]"#))
    }

    /// Unfolds the section of versions.
    fn versions(&self) -> Locator {
        self.menu.locator("[data-model-pinned-toggle]")
    }

    /// What a screen reader says of the field beside its name. It is empty until the stored value is an alias.
    #[track_caller]
    fn expect_description(&self, text: &str) {
        expect(&self.input).to_have_accessible_description(text);
    }

    #[track_caller]
    fn expect_targets(&self) {
        expect(&self.menu.locator("[data-model-alias-target]")).to_have_texts(&[
            "Opus 5.5",
            "Fable 5.1",
            "Sonnet 5.5",
        ]);
    }

    /// One row for each alias in the order of the agent, with the version that it runs.
    #[track_caller]
    fn expect_latest_group(&self) {
        let ids = self.aliases().evaluate_all(
            "(buttons) => buttons.map((button) => button.getAttribute('data-model-alias'))",
        );
        assert_eq!(ids, json!(["opus", "fable", "sonnet"]));
        self.expect_targets();
    }

    #[track_caller]
    fn expect_folded_versions(&self) {
        expect(&self.versions()).to_have_text(pattern(r"Specific versions \(7\)", ""));
    }
}
