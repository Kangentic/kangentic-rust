//! A task's conversation with a tab for each column it was in: `ConversationBody.tsx`.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::TaskReportRouteColumn;
use kangentic_ui_common::badges::isolated_badge::IsolatedIcon;
use kangentic_ui_common::controls::tabs::{TabItem, Tabs, TabsFit, tab_ids};
use kangentic_ui_common::marks::swimlane_icons::{ColumnGlyph, ColumnIcon};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{LOADER_CIRCLE, MESSAGE_SQUARE};

use super::conversation_skeleton::ConversationSkeleton;
use super::conversation_view::ConversationView;
use super::route_slice::ALL_CONVERSATION_TAB;
use super::use_conversation_state::ConversationState;

const DEFAULT_TAB_ID_PREFIX: &str = "conversation-route";

fn column_tab(column: &TaskReportRouteColumn, is_isolated: bool) -> TabItem {
    let icon = ColumnIcon {
        icon: column.icon.clone(),
        role: column.role.clone(),
    };
    TabItem {
        id: column.swimlane_id.clone(),
        label: column.name.clone(),
        icon: Some(rsx! {
            ColumnGlyph { column: icon, size: 14.0, color: column.color.clone() }
        }),
        badge: is_isolated.then(|| {
            rsx! {
                IsolatedIcon { size: 13.0, explained: true }
            }
        }),
    }
}

/// What a host draws of [`use_conversation_state`](super::use_conversation_state::use_conversation_state). The host
/// is drawn again when the state changes, and draws this.
#[component]
pub fn ConversationBody(
    state: ConversationState,
    is_focused: bool,
    auto_follow_new_messages: bool,
    /// For a page that shows two conversations at once.
    #[props(default = DEFAULT_TAB_ID_PREFIX.to_owned())]
    tab_id_prefix: String,
) -> Element {
    let select_tab = {
        let state = state.clone();
        use_callback(move |tab: String| state.select_tab(&tab))
    };
    let consume_scroll = {
        let state = state.clone();
        use_callback(move |()| state.consume_scroll())
    };
    let ConversationState {
        response,
        ready,
        route,
        show_tabs,
        active_tab,
        column_on_screen,
        isolated_swimlane_ids,
        paging,
        view_paging,
        slice,
        visible_entries,
        view_scroll_target,
        view_initial_position,
        search_placeholder,
        ..
    } = state;
    let Some(response) = response.filter(|_| ready) else {
        return rsx! {
            div { class: "flex-1 min-h-0 flex items-center justify-center",
                Icon { icon: LOADER_CIRCLE, size: 20.0, class: "animate-spin text-fg-muted" }
            }
        };
    };
    let tabs = || {
        let all = TabItem {
            id: ALL_CONVERSATION_TAB.to_owned(),
            label: t!("All"),
            ..TabItem::default()
        };
        let columns = route
            .iter()
            .map(|column| column_tab(column, isolated_swimlane_ids.contains(&column.swimlane_id)));
        std::iter::once(all).chain(columns).collect::<Vec<_>>()
    };
    let ids = show_tabs.then(|| tab_ids(&tab_id_prefix, &active_tab));
    let empty_column = column_on_screen.filter(|_| visible_entries.is_empty());
    let about = response.about.clone();
    // Another tab, or another window of the history, is another view with its own place and its own open cards.
    let view_key = format!("{active_tab}:{}", paging.generation);
    rsx! {
        if show_tabs {
            Tabs {
                tabs: tabs(),
                selected_id: active_tab,
                onselect: select_tab,
                aria_label: t!("Conversation sections"),
                id_prefix: tab_id_prefix,
                fit: TabsFit::IconsThenScroll,
                test_id: "conversation-route-tabs",
            }
        }
        div {
            role: show_tabs.then_some("tabpanel"),
            id: ids.as_ref().map(|ids| ids.panel_id.clone()),
            "aria-labelledby": ids.as_ref().map(|ids| ids.tab_id.clone()),
            class: "flex min-h-0 flex-1 flex-col",
            if paging.jumping {
                ConversationSkeleton { label_ts: paging.jump_label_ts, class: "min-h-0 flex-1" }
            } else if let Some(column) = empty_column {
                div {
                    class: "flex flex-1 flex-col items-center justify-center gap-2 px-6 text-center",
                    "data-testid": "conversation-route-empty",
                    Icon { icon: MESSAGE_SQUARE, size: 24.0, class: "text-fg-disabled" }
                    div { class: "text-sm font-semibold text-fg-tertiary",
                        {t!("No conversation in {columnName}", columnName = column.name.as_str())}
                    }
                    div { class: "text-sm text-fg-muted",
                        {t!("The agent did not run while the task was in {columnName}.", columnName = column.name.as_str())}
                    }
                }
            } else {
                // A list of one, because only a list tells its members by their key.
                for key in [view_key] {
                    ConversationView {
                        key: "{key}",
                        entries: visible_entries.clone(),
                        degraded: about.degraded,
                        source: about.source,
                        unavailable_reason: about.unavailable_reason,
                        agent_name: about.agent_name.clone(),
                        archived_agent_name: about.archived_agent_name.clone().flatten(),
                        scroll_to_turn_uuid: view_scroll_target.clone(),
                        onconsumedscroll: consume_scroll,
                        auto_follow_new_messages,
                        initial_position: view_initial_position.clone(),
                        is_focused,
                        slice: slice.clone(),
                        search_placeholder: search_placeholder.clone(),
                        paging: view_paging.clone(),
                    }
                }
            }
        }
    }
}
