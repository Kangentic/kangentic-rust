//! What `BoardManagerDialog.tsx` works out of the columns as they are edited: the rows of the rail and of the
//! overview, the models a column can pick, and which rows of a column's page have changes.

use indexmap::{IndexMap, IndexSet};
use kangentic_i18n::{compare_text, t};
use kangentic_shared_content::automations::filter::task_filter_to_json;
use kangentic_shared_content::automations::first_message::normalize_first_message_condition;
use kangentic_shared_content::automations::manifest::can_trigger_run;
use kangentic_shared_domain::agent::newer_model_for;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    AgentDetectionInfo, AutomationTrigger, DEFAULT_AGENT, ModelAliasOption, Project, SessionTarget,
    Swimlane, default_permissions, permission_label,
};
use kangentic_ui_hooks::agents::use_known_models::union_known_models;
use kangentic_ui_utils_board::format::format_tokens::{
    build_offered_ids_by_display_name, model_alias_title, model_row_label,
};

use crate::automation::automation_drafts::{
    column_facts, is_column_dirty, runnable_automation_counts, runnable_rows,
};
use crate::column::column_drafts::{ProfileField, overview_value_changed};
use crate::column::column_rail::RailRow;
use crate::column::columns_overview::{OverviewFlag, OverviewRow, OverviewValue};
use crate::dialog_parts::{is_terminal, role_name};
use crate::manager_state::ManagerState;

/// The agent of a project's columns that name none.
#[must_use]
pub fn default_agent_of(project: Option<&Project>) -> String {
    project.map_or_else(
        || DEFAULT_AGENT.to_owned(),
        |project| project.default_agent.clone(),
    )
}

#[must_use]
pub fn agent_named<'agents>(
    agents: &'agents [AgentDetectionInfo],
    name: &str,
) -> Option<&'agents AgentDetectionInfo> {
    agents.iter().find(|agent| agent.name == name)
}

/// The name the user reads for an agent, or its own one when it is not in the list.
#[must_use]
pub fn agent_label(agents: &[AgentDetectionInfo], name: &str) -> String {
    agent_named(agents, name).map_or_else(|| name.to_owned(), |agent| agent.display_name.clone())
}

/// What the rows are made of.
pub struct RowSources<'app> {
    pub manager: &'app ManagerState,
    pub agents: &'app [AgentDetectionInfo],
    pub default_agent: &'app str,
    /// The models that were seen in use, by agent.
    pub discovered_models: &'app IndexMap<String, Vec<String>>,
}

impl RowSources<'_> {
    /// Each column with its profile laid over it.
    fn lanes(&self) -> impl Iterator<Item = Swimlane> {
        let order = self.manager.lane_order.iter();
        order.filter_map(|id| self.manager.shown_column(id))
    }

    fn agent_of(&self, lane: &Swimlane) -> Option<&AgentDetectionInfo> {
        let name = lane.agent_override.as_deref().unwrap_or(self.default_agent);
        agent_named(self.agents, name)
    }

    #[must_use]
    pub fn rail_rows(&self) -> Vec<RailRow> {
        self.lanes().map(|lane| self.rail_row(lane)).collect()
    }

    fn rail_row(&self, lane: Swimlane) -> RailRow {
        let manager = self.manager;
        let applies = !is_terminal(&lane);
        let agent = self.agent_of(&lane);
        let facts = column_facts(
            &lane,
            agent.and_then(|agent| agent.reports_turn_end),
            agent.and_then(|agent| agent.reports_user_messages),
        );
        let counts = runnable_automation_counts(manager.rows_of(&lane.id), &facts);
        let named = lane.agent_override.as_deref();
        let named = named.filter(|name| applies && !name.is_empty());
        let original = manager.originals.get(&lane.id);
        RailRow {
            agent_override_label: named.map(|name| agent_label(self.agents, name)),
            isolated: applies && lane.session_target == SessionTarget::Isolated,
            automation_count: counts.enter + counts.turn_end + counts.exit,
            dirty: manager.is_column_changed(&lane.id),
            tab_name: original.map_or_else(|| lane.name.clone(), |original| original.name.clone()),
            id: lane.id,
            name: lane.name,
            color: lane.color,
            icon: lane.icon,
            role: lane.role,
        }
    }

    #[must_use]
    pub fn overview_rows(&self) -> Vec<OverviewRow> {
        self.lanes().map(|lane| self.overview_row(lane)).collect()
    }

    fn overview_row(&self, lane: Swimlane) -> OverviewRow {
        let manager = self.manager;
        let profile = manager.active_profile();
        let chipped =
            |field, column_pins| overview_value_changed(profile, &lane.id, field, column_pins);

        let is_terminal = is_terminal(&lane);
        let terminal_name = lane.role.as_ref().filter(|_| is_terminal).map(role_name);
        let agent_reason = terminal_name.as_ref().map_or_else(
            || t!("Start an agent here is off."),
            |name| {
                t!(
                    "Sessions don't run in {terminalName} columns.",
                    terminalName = name
                )
            },
        );
        let agent_applies = !is_terminal && lane.auto_spawn;
        let value = |label: String, changed: bool| OverviewValue {
            label,
            changed: agent_applies && changed,
            applicable: agent_applies,
            reason: (!agent_applies).then(|| agent_reason.clone()),
            ..OverviewValue::default()
        };
        let flag = |on: bool, applicable: bool, aria_label: String| OverviewFlag {
            on: applicable && on,
            applicable,
            reason: (!applicable).then(|| agent_reason.clone()),
            aria_label,
        };

        let named = lane
            .agent_override
            .as_deref()
            .filter(|name| !name.is_empty());
        let agent = self.agent_of(&lane);
        let permissions = agent.map_or_else(default_permissions, |agent| agent.permissions.clone());
        let effort = lane
            .effort_override
            .clone()
            .filter(|effort| !effort.is_empty());
        let is_isolated = lane.session_target == SessionTarget::Isolated;
        let default_label = || t!("Default", context: "board overview value");
        let mode = lane.permission_mode.as_ref();
        let permission = mode.map_or_else(default_label, |mode| {
            permission_label(&permissions, mode.as_str()).to_owned()
        });

        let rows = manager.rows_of(&lane.id);
        let facts = column_facts(
            &lane,
            agent.and_then(|agent| agent.reports_turn_end),
            agent.and_then(|agent| agent.reports_user_messages),
        );
        let counts = runnable_automation_counts(rows, &facts);
        let counted = |count: usize, trigger| {
            let names = runnable_rows(rows, &facts, trigger);
            let names: Vec<&str> = names.into_iter().map(|row| row.name.as_str()).collect();
            OverviewValue {
                label: count.to_string(),
                changed: count > 0,
                applicable: true,
                reason: Some(names.join(", ")),
                ..OverviewValue::default()
            }
        };
        let turn_end_refusal = match &terminal_name {
            Some(name) => Some(t!(
                "Nothing runs at a turn end in {terminalName}.",
                terminalName = name
            )),
            None => can_trigger_run(&facts, AutomationTrigger::TurnEnd)
                .err()
                .map(|reason| reason.show()),
        };
        let on_turn_end = match turn_end_refusal {
            Some(reason) => OverviewValue {
                label: "0".to_owned(),
                reason: Some(reason),
                ..OverviewValue::default()
            },
            None => counted(counts.turn_end, AutomationTrigger::TurnEnd),
        };

        OverviewRow {
            dirty: manager.is_column_changed(&lane.id)
                || is_column_dirty(
                    manager.automation_originals.get(&lane.id),
                    manager.automation_drafts.get(&lane.id),
                ),
            auto_spawn: flag(lane.auto_spawn, !is_terminal, t!("Start an agent here")),
            agent: value(
                agent_label(self.agents, named.unwrap_or(self.default_agent)),
                chipped(ProfileField::AgentOverride, named.is_some()),
            ),
            model: self.model_of(&lane, agent, &value, &chipped),
            permission: value(
                permission,
                chipped(ProfileField::PermissionMode, mode.is_some()),
            ),
            handoff: flag(
                lane.handoff_context,
                agent_applies,
                t!("Hand off context when the agent changes"),
            ),
            session: OverviewValue {
                is_isolated,
                ..value(
                    if is_isolated {
                        t!("Isolated", context: "session target")
                    } else {
                        t!("Main", context: "session target")
                    },
                    chipped(ProfileField::SessionTarget, is_isolated),
                )
            },
            one_at_a_time: flag(
                lane.max_agents.is_some(),
                agent_applies,
                t!("Run one agent in this column at a time"),
            ),
            effort: {
                let is_set = effort.is_some();
                value(
                    effort.unwrap_or_else(default_label),
                    chipped(ProfileField::EffortOverride, is_set),
                )
            },
            on_enter: counted(counts.enter, AutomationTrigger::Enter),
            on_turn_end,
            on_exit: counted(counts.exit, AutomationTrigger::Exit),
            id: lane.id,
            name: lane.name,
            color: lane.color,
            icon: lane.icon,
            role: lane.role,
        }
    }

    fn model_of(
        &self,
        lane: &Swimlane,
        agent: Option<&AgentDetectionInfo>,
        value: &impl Fn(String, bool) -> OverviewValue,
        chipped: &impl Fn(ProfileField, bool) -> bool,
    ) -> OverviewValue {
        let model = lane.model_override.as_deref().map(js::trim);
        let Some(model) = model.filter(|model| !model.is_empty()) else {
            return value(
                t!("Default", context: "board overview value"),
                chipped(ProfileField::ModelOverride, false),
            );
        };
        let capabilities = agent.and_then(|agent| agent.capabilities.as_ref());
        let names = capabilities.and_then(|capabilities| capabilities.model_display_names.clone());
        let names = names.unwrap_or_default();
        let shown = value(
            model_row_label(model, &names),
            chipped(ProfileField::ModelOverride, true),
        );
        if !shown.applicable {
            return shown;
        }
        let aliases = capabilities.and_then(|capabilities| capabilities.model_aliases.as_deref());
        let agent_name = lane.agent_override.as_deref().unwrap_or(self.default_agent);
        let known = union_known_models(
            capabilities.and_then(|capabilities| capabilities.models.as_deref()),
            self.discovered_models.get(agent_name).map(Vec::as_slice),
        );
        OverviewValue {
            tip: model_alias_title(model, aliases.unwrap_or_default(), &names),
            newer: newer_model_for(model, &known).map(|newer| model_row_label(&newer, &names)),
            ..shown
        }
    }
}

/// The models a column with this agent can pick: those that are known, and those other columns have in this dialog.
/// One written the way the app shows it ("Opus") is the row it names, and no model of its own.
#[must_use]
pub fn pickable_models(
    known_models: &[String],
    aliases: &[ModelAliasOption],
    display_names: &IndexMap<String, String>,
    manager: &ManagerState,
    agent: &str,
    default_agent: &str,
) -> Vec<String> {
    let offered = known_models
        .iter()
        .chain(aliases.iter().map(|alias| &alias.id));
    let offered: Vec<String> = offered.cloned().collect();
    let offered_by_name = build_offered_ids_by_display_name(&offered, display_names);
    let of_columns = manager.drafts.values().filter_map(|lane| {
        let model = lane
            .model_override
            .as_ref()
            .filter(|model| !model.is_empty())?;
        let is_same_agent = lane.agent_override.as_deref().unwrap_or(default_agent) == agent;
        let is_offered = offered_by_name.contains_key(&js::trim(model).to_lowercase());
        (is_same_agent && !is_offered).then_some(model)
    });
    let models: IndexSet<&String> = known_models.iter().chain(of_columns).collect();
    let mut models: Vec<String> = models.into_iter().cloned().collect();
    models.sort_by(|left, right| compare_text(left, right));
    models
}

/// The automations of a column with changes that are not saved.
#[must_use]
pub fn changed_automation_ids(manager: &ManagerState, column_id: &str) -> Vec<String> {
    let originals = manager.automation_originals.get(column_id);
    let changed = manager.rows_of(column_id).iter().filter(|row| {
        let before = originals.and_then(|rows| rows.iter().find(|before| before.id == row.id));
        before.is_none_or(|before| {
            is_column_dirty(Some(&vec![before.clone()]), Some(&vec![(*row).clone()]))
        })
    });
    changed.map(|row| row.id.clone()).collect()
}

/// Whether the message a column opens with has changes that are not saved.
#[must_use]
pub fn is_first_message_changed(manager: &ManagerState, column: &Swimlane) -> bool {
    let saved = manager.originals.get(&column.id);
    let saved_condition = saved.and_then(|saved| saved.first_message_condition.as_deref());
    column.first_message_enabled != saved.is_none_or(|saved| saved.first_message_enabled)
        || column.first_message.as_ref() != saved.and_then(|saved| saved.first_message.as_ref())
        || task_filter_to_json(column.first_message_filter.as_ref())
            != task_filter_to_json(saved.and_then(|saved| saved.first_message_filter.as_ref()))
        || normalize_first_message_condition(column.first_message_condition.as_deref())
            != normalize_first_message_condition(saved_condition)
}
