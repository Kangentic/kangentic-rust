//! The fields for a model in the settings.
use serde_json::{Value, json};

use super::{ModelField, SONNET_TARGET, project_with, project_with_aliases};
use crate::app::open_settings;
use crate::expect::{expect, poll, until_it_passes};
use crate::locator::{Find, Role};
use crate::page::Page;
use crate::steps::must;

/// Somebody with no history, whose agent named no model.
pub fn typed_name() {
    let page = project_with(&json!({ "claude": { "capabilities": {
        "effortLevels": ["low", "high"], "supportsModelOverride": true,
    } } }));
    page.get_by_test_id("settings-button").click();
    page.get_by_role(&Role::exactly("button", "Agent")).click();
    let typed = "my-own-model-1";
    let field = ModelField::new(&page, "project-default-model").input;
    expect(&field).to_be_visible();
    field.fill(typed);
    field.press("Enter");
    expect(&field).to_have_value(typed);
    poll(|| {
        page.evaluate(
            "async () => (await window.electronAPI.projects.getCurrent())?.default_model ?? null",
        )
    })
    .to_be(typed);
}

pub fn default_model() {
    let page = project_with_aliases();
    open_settings(&page);
    page.get_by_role(&Role::exactly("button", "Agent")).click();
    let model = ModelField::new(&page, "project-default-model");
    expect(&model.input).timeout(3_000).to_be_visible();
    model.button("Open dropdown").click();
    expect(&model.menu).timeout(3_000).to_be_visible();
    expect(&model.aliases()).to_have_count(3);
    model.expect_targets();
}

/// A setting for an agent that answers in the background.
struct Setting {
    /// Its part of the config.
    section: &'static str,
    tab: &'static str,
    field: &'static str,
    /// The field for the model is there only once an agent is chosen, and what else the tab asks for is on.
    needs_index: bool,
}

const AUTOMATION: Setting = Setting {
    section: "automation",
    tab: "workflows",
    field: "automation-agent-model",
    needs_index: false,
};
/// The same rows. They ask what the CLI itself can do, and not what a run for an answer can.
const WORKFLOW: Setting = Setting {
    section: "workflows",
    tab: "workflows",
    field: "workflow-agent-setting-model",
    needs_index: false,
};
const KNOWLEDGE: Setting = Setting {
    section: "knowledgeGraph",
    tab: "knowledgeGraph",
    field: "knowledge-graph-answer-model",
    needs_index: true,
};

impl Setting {
    /// Opens the settings where the field is, with an agent chosen and this model stored.
    #[track_caller]
    fn open(&self, stored: Option<&str>) -> (Page, ModelField) {
        let page = project_with_aliases();
        let mut wanted = if self.needs_index {
            json!({ "indexingEnabled": true, "enabled": true, "agent": "claude" })
        } else {
            json!({ "agent": "claude" })
        };
        if let Some(model) = stored {
            wanted["model"] = json!(model);
        }
        self.save(&page, &wanted);

        let model = ModelField::new(&page, self.field);
        let panel = page.get_by_test_id("settings-panel");
        until_it_passes(12_000, || {
            if !panel.is_visible() {
                page.get_by_test_id("settings-button").click();
            }
            expect(&panel).timeout(2_000).to_be_visible();
            let tab = page.get_by_test_id(&format!("settings-tab-{}", self.tab));
            must("the tab", tab.try_click(2_000));
            expect(&model.input).timeout(2_000).to_be_visible();
        });
        (page, model)
    }

    /// Saves it the way the settings do, and waits until the page has it.
    #[track_caller]
    fn save(&self, page: &Page, wanted: &Value) {
        let given = json!({ "section": self.section, "wanted": wanted });
        page.evaluate_with(
            "async ({ section, wanted }) => {
              await window.electronAPI.config.set({ [section]: wanted });
              await window.__zustandStores?.config.getState().loadConfig();
            }",
            &given,
        );
        poll(|| {
            page.evaluate_with(
                "({ section, wanted }) => {
                  const held = window.__zustandStores?.config.getState().globalConfig[section];
                  return Object.entries(wanted).every(([field, value]) => held?.[field] === value);
                }",
                &given,
            )
        })
        .to_be(true);
    }

    #[track_caller]
    fn leads_with_latest(&self) {
        let (page, model) = self.open(None);
        model.input.click();
        expect(&model.menu).timeout(3_000).to_be_visible();
        expect(&model.aliases()).to_have_count(3);
        model.expect_latest_group();
        model.expect_folded_versions();

        model.alias("sonnet").click();
        expect(&model.input).to_have_value("Sonnet");
        model.expect_description(SONNET_TARGET);
        poll(|| {
            page.evaluate_with(
                "(section) => window.__zustandStores?.config.getState().globalConfig[section]?.model ?? null",
                self.section,
            )
        })
        .to_be("sonnet");
    }

    /// A version that was stored before the agent had aliases.
    #[track_caller]
    fn reads_a_version(&self) {
        let (_page, model) = self.open(Some("claude-sonnet-5-5"));
        expect(&model.input).to_have_value("Sonnet 5.5");
        model.expect_description("");
        model.input.click();
        expect(&model.menu).timeout(3_000).to_be_visible();
        expect(&model.aliases()).to_have_count(3);
        expect(&model.version("claude-sonnet-5-5")).to_be_visible();
    }
}

pub fn automation_picks() {
    AUTOMATION.leads_with_latest();
}

pub fn workflow_picks() {
    WORKFLOW.leads_with_latest();
}

pub fn knowledge_picks() {
    KNOWLEDGE.leads_with_latest();
}

pub fn automation_reads() {
    AUTOMATION.reads_a_version();
}

pub fn workflow_reads() {
    WORKFLOW.reads_a_version();
}

pub fn knowledge_reads() {
    KNOWLEDGE.reads_a_version();
}
