//! The page of one column in the Column Manager: its settings, and beside them its automations.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{AgentDetectionInfo, AutomationTrigger, Project, Swimlane};
use kangentic_ui_common::page::ElementRef;
use kangentic_ui_kit::icon::{BOT, MESSAGE_SQUARE};
use kangentic_ui_stores::Shared;

use crate::board_manager::agent_card::AgentFields;
use crate::board_manager::automation_drafts::{AutomationDraft, move_row, remove_row, set_enabled};
use crate::board_manager::automations_pane::{AutomationMove, AutomationsPane, FirstMessageRowState};
use crate::board_manager::dialog_parts::{
    DetailIdentityHeader, DisabledSectionNotice, is_terminal, role_name,
};
use crate::board_manager::form_layout::SectionCard;
use crate::board_manager::general_card::GeneralCard;
use crate::board_manager::manager_rows::{
    agent_named, changed_automation_ids, default_agent_of, is_first_message_changed,
};
use crate::board_manager::manager_state::ManagerState;
use crate::board_manager::sessions_card::SessionsFields;

/// The automation whose dialog is open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditedRow {
    pub column_id: String,
    pub row_id: String,
    /// The picker just added it, so Cancel takes it out again.
    pub is_new: bool,
}

/// Where a new automation goes, and the button that asked for it.
#[derive(Clone, PartialEq)]
pub struct PickerPlace {
    pub column_id: String,
    pub trigger: AutomationTrigger,
    pub anchor: ElementRef,
}

/// The dialogs and the menu a column's page can open over it.
#[derive(Clone, Copy, PartialEq)]
pub struct Overlays {
    pub picker: Signal<Option<PickerPlace>>,
    pub edited_row: Signal<Option<EditedRow>>,
    /// The column whose first message is being edited.
    pub first_message_of: Signal<Option<String>>,
    pub is_icon_picker_open: Signal<bool>,
}

#[component]
pub fn ColumnPage(
    manager: Signal<ManagerState>,
    /// The column that shows, with the profile over it.
    draft: Swimlane,
    agents: Shared<Vec<AgentDetectionInfo>>,
    project: Option<Shared<Project>>,
    mut overlays: Overlays,
    name_field: ElementRef,
    is_custom_open: Signal<bool>,
    hex_input: Signal<String>,
    onsave: EventHandler<()>,
) -> Element {
    let state = manager.read();
    let is_under_profile = state.active_profile_id.is_some();
    let terminal_role = draft.role.as_ref().filter(|_| is_terminal(&draft)).map(role_name);
    let runs_sessions = terminal_role.is_none() && draft.auto_spawn;
    let sessions_notice = terminal_role.as_ref().map_or_else(
        || {
            t!(
                "Turn on \"Start an agent here\" in the Agent section to enable {label}.",
                label = t!("Sessions")
            )
        },
        |name| {
            t!(
                "Sessions don't run in {terminalName} columns.",
                terminalName = name
            )
        },
    );
    rsx! {
        // A container of its own, because the queries of an element go by one around it.
        div { class: "flex-1 min-w-0 flex flex-col min-h-0 @container",
            DetailIdentityHeader {
                draft: draft.clone(),
                position: state.place_of(&state.active_id),
                total: state.lane_order.len(),
                profile_name: state.active_profile().map(|profile| profile.name.clone()),
            }
            div { class: "flex-1 min-h-0 min-w-0 overflow-y-auto @[1100px]:overflow-hidden p-7 @container [scrollbar-gutter:stable] @[1100px]:[scrollbar-gutter:auto]",
                div { class: "flex w-full max-w-[2100px] mx-auto flex-col gap-6 @[1100px]:h-full @[1100px]:min-h-0 @[1100px]:flex-row",
                    div { class: "flex-1 min-w-0 @container @[1100px]:min-h-0 @[1100px]:overflow-y-auto",
                        div { class: "flex flex-col gap-6",
                            if is_under_profile {
                                div { class: "pt-4",
                                    DisabledSectionNotice {
                                        reason: t!(
                                            "Name, description, color, and icon are shared by every profile. Switch to Default to edit them."
                                        ),
                                    }
                                }
                            } else {
                                GeneralCard {
                                    manager,
                                    draft: draft.clone(),
                                    name_field,
                                    is_custom_open,
                                    hex_input,
                                    onsave,
                                    onpickicon: move |()| overlays.is_icon_picker_open.set(true),
                                }
                            }
                            SectionCard { id: "agent", label: t!("Agent"), icon: BOT,
                                if let Some(name) = &terminal_role {
                                    DisabledSectionNotice {
                                        reason: t!(
                                            "Sessions don't run in {roleName} columns, so {label} doesn't apply.",
                                            roleName = name,
                                            label = t!("Agent")
                                        ),
                                    }
                                } else {
                                    AgentFields {
                                        manager,
                                        draft: draft.clone(),
                                        agents: agents.clone(),
                                        project: project.clone(),
                                    }
                                }
                            }
                            SectionCard { id: "auto", label: t!("Sessions"), icon: MESSAGE_SQUARE,
                                if runs_sessions {
                                    SessionsFields { manager, draft: draft.clone(), is_under_profile }
                                } else {
                                    DisabledSectionNotice { reason: sessions_notice }
                                }
                            }
                        }
                    }
                    div { class: "w-full shrink-0 @[1100px]:flex-1 @[1100px]:w-auto @[1100px]:min-w-0 @[1100px]:shrink @[1100px]:min-h-0 @[1100px]:overflow-y-auto",
                        ColumnAutomations {
                            manager,
                            draft,
                            agents,
                            default_agent: default_agent_of(project.as_deref()),
                            overlays,
                            runs_sessions,
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn ColumnAutomations(
    mut manager: Signal<ManagerState>,
    draft: Swimlane,
    agents: Shared<Vec<AgentDetectionInfo>>,
    default_agent: String,
    mut overlays: Overlays,
    runs_sessions: bool,
) -> Element {
    let agent = agent_named(&agents, draft.agent_override.as_deref().unwrap_or(&default_agent));
    let id = draft.id.clone();
    let add = use_callback({
        let id = id.clone();
        move |(trigger, anchor)| {
            overlays.picker.set(Some(PickerPlace {
                column_id: id.clone(),
                trigger,
                anchor,
            }));
        }
    });
    let edit = use_callback({
        let id = id.clone();
        move |row: AutomationDraft| {
            overlays.edited_row.set(Some(EditedRow {
                column_id: id.clone(),
                row_id: row.id,
                is_new: false,
            }));
        }
    });
    let delete = use_callback({
        let id = id.clone();
        move |row: AutomationDraft| {
            manager.write().update_rows(&id, |rows| remove_row(rows, &row.id));
        }
    });
    let toggle = use_callback({
        let id = id.clone();
        move |(row, is_on): (AutomationDraft, bool)| {
            manager
                .write()
                .update_rows(&id, |rows| set_enabled(rows, &row.id, is_on));
        }
    });
    let reorder = use_callback({
        let id = id.clone();
        move |moved: AutomationMove| {
            manager
                .write()
                .update_rows(&id, |rows| move_row(rows, &moved.id, moved.trigger, moved.index));
        }
    });
    let edit_first = use_callback({
        let id = id.clone();
        move |()| overlays.first_message_of.set(Some(id.clone()))
    });
    let toggle_first = use_callback({
        let id = id.clone();
        move |is_on| {
            manager
                .write()
                .update_column(&id, |column| column.first_message_enabled = is_on);
        }
    });
    let reset_first = use_callback(move |()| {
        manager
            .write()
            .update_column(&id, |column| column.first_message = None);
    });

    let state = manager.read();
    // Only where an agent starts: a first message needs a first agent.
    let first_message = runs_sessions.then(|| FirstMessageRowState {
        enabled: draft.first_message_enabled,
        message: draft.first_message.clone(),
        filter: draft.first_message_filter.clone(),
        condition: draft.first_message_condition.clone(),
        dirty: is_first_message_changed(&state, &draft),
        onedit: edit_first,
        ontoggle: toggle_first,
        onreset: reset_first,
    });
    rsx! {
        AutomationsPane {
            reports_turn_end: agent.and_then(|agent| agent.reports_turn_end),
            reports_user_messages: agent.and_then(|agent| agent.reports_user_messages),
            drafts: state.rows_of(&draft.id).to_vec(),
            read_only: state.active_profile_id.is_some(),
            dirty_ids: changed_automation_ids(&state, &draft.id),
            column: draft,
            onadd: add,
            onedit: edit,
            ondelete: delete,
            ontoggle: toggle,
            onreorder: reorder,
            first_message,
        }
    }
}
