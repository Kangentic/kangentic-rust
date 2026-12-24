//! The Sessions card of a column: what an agent arrives with, which conversation it goes on with, and how many run.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::sessions::snap_spawn_strategy_to_target;
use kangentic_shared_types::{Number, OrUnknown, SessionSpawnStrategy, SessionTarget, Swimlane};
use kangentic_ui_common::choice_card::ChoiceCard;
use kangentic_ui_common::isolated_badge::IsolatedIcon;
use kangentic_ui_common::segmented_control::SegmentedControlOption;
use kangentic_ui_common::toggle_card::ToggleCard;

use crate::board_manager::form_layout::{SECTION_FULL_SPAN, SECTION_GRID_CLASS};
use crate::board_manager::manager_state::ManagerState;

fn session_target_options() -> Vec<SegmentedControlOption<OrUnknown<SessionTarget>>> {
    let option = |value: SessionTarget, label: String, icon: Option<Element>, tip: String, test_id: &str| {
        SegmentedControlOption {
            value: value.into(),
            label,
            aria_label: None,
            icon,
            trailing: None,
            test_id: Some(test_id.to_owned()),
            tip: Some(tip),
            disabled: false,
            disabled_reason: None,
        }
    };
    vec![
        option(
            SessionTarget::Main,
            t!("Main", context: "session target"),
            None,
            t!("Share the task's conversation with the other columns."),
            "column-session-target-main",
        ),
        option(
            SessionTarget::Isolated,
            t!("Isolated", context: "session target"),
            Some(rsx! {
                IsolatedIcon { size: 12.0 }
            }),
            t!("Start a new conversation on every entry."),
            "column-session-target-isolated",
        ),
    ]
}

/// The strategy goes with the target. Without that, an isolated column would go on with its last conversation.
fn pick_target(column: &mut Swimlane, target: OrUnknown<SessionTarget>) {
    if let Some(next) = target.known().filter(|next| column.session_target != *next) {
        let other = match next {
            SessionTarget::Main => SessionTarget::Isolated,
            SessionTarget::Isolated => SessionTarget::Main,
        };
        // For another target, the strategy before does not count.
        let strategy = snap_spawn_strategy_to_target(other, next, SessionSpawnStrategy::CreateOrResume);
        column.session_spawn_strategy = strategy.into();
    }
    column.session_target = target;
}

/// The fields of the card, for a column where an agent starts.
#[component]
pub fn SessionsFields(
    mut manager: Signal<ManagerState>,
    /// The column that shows.
    draft: Swimlane,
    is_under_profile: bool,
) -> Element {
    let handoff_info = format!(
        "{}\n\n{}",
        t!(
            "When a task enters this column and the assigned agent differs from the one that ran in the previous column, Kangentic injects the previous session's transcript as the first message, so the new agent continues with full context instead of starting from the task description alone."
        ),
        t!(
            "Same-agent moves (e.g. Claude to Claude) resume natively via the agent's own session id and ignore this setting."
        ),
    );
    rsx! {
        div { class: SECTION_GRID_CLASS,
            div { class: SECTION_FULL_SPAN,
                ToggleCard {
                    label: t!("Hand off context when the agent changes"),
                    description: t!(
                        "The new agent picks up the previous agent's conversation instead of starting from the task description."
                    ),
                    checked: draft.handoff_context,
                    onchange: move |is_on| {
                        manager.write().update_active(|column| column.handoff_context = is_on);
                    },
                    info: handoff_info,
                }
            }
            div { class: SECTION_FULL_SPAN,
                ChoiceCard {
                    label: t!("Which conversation this column uses"),
                    description: t!(
                        "Main continues the task's conversation, and Isolated starts a new one on every entry."
                    ),
                    info: t!(
                        "Columns share the task's main conversation unless you give this one its own. An isolated column starts a new conversation on every entry, which suits a code review or any pass that should not inherit the work before it."
                    ),
                    options: session_target_options(),
                    value: draft.session_target,
                    onchange: move |target| {
                        manager.write().update_active(|column| pick_target(column, target));
                    },
                    test_id: "column-session-target",
                }
            }
            div { class: SECTION_FULL_SPAN,
                ToggleCard {
                    label: t!("Run one agent in this column at a time"),
                    description: t!("Other tasks wait below it and start from the top down."),
                    info: t!(
                        "Counts tasks whose agent is working or waiting on you. Max concurrent sessions in Settings still applies."
                    ),
                    disabled: is_under_profile,
                    checked: draft.max_agents.is_some(),
                    onchange: move |is_on: bool| {
                        let most = is_on.then(|| Number::from(1));
                        manager.write().update_active(|column| column.max_agents = most);
                    },
                    test_id: "column-one-at-a-time",
                }
            }
        }
    }
}
