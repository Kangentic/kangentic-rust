//! What the window of a finished task shows instead of a terminal: `CompletedTaskView.tsx`.

use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{ConversationTabRequest, Task};
use kangentic_ui_common::controls::tabs::{TabItem, Tabs, TabsFit, tab_ids};
use kangentic_ui_stores::Shared;
use kangentic_ui_stores_board::screen::{SESSIONS, use_effect_on, use_shown};
use kangentic_ui_stores_board::sessions::CompletedTab;

use super::completed_changes_tab::{CompletedChangesTab, completed_changes_entity_id};
use super::completed_conversation_tab::CompletedConversationTab;
use super::completed_header_strip::CompletedHeaderStrip;
use super::summary_tab::{OpenFile, SummaryTab};
use super::usage_tab::UsageTab;
use super::use_task_report::{use_task_changes, use_task_report};
use crate::app::use_task_detail_app;
use crate::elsewhere::ConversationOpen;

const ID_PREFIX: &str = "completed-task";

const TABS: [CompletedTab; 5] = [
    CompletedTab::Summary,
    CompletedTab::Changes,
    CompletedTab::Conversation,
    CompletedTab::Usage,
    CompletedTab::Description,
];

const fn tab_id(tab: CompletedTab) -> &'static str {
    match tab {
        CompletedTab::Summary => "summary",
        CompletedTab::Changes => "changes",
        CompletedTab::Conversation => "conversation",
        CompletedTab::Usage => "usage",
        CompletedTab::Description => "description",
    }
}

fn tab_label(tab: CompletedTab) -> String {
    match tab {
        CompletedTab::Summary => t!("Summary", context: "tab"),
        CompletedTab::Changes => t!("Changes", context: "tab"),
        CompletedTab::Conversation => t!("Conversation", context: "tab"),
        CompletedTab::Usage => t!("Usage", context: "tab"),
        CompletedTab::Description => t!("Description", context: "tab"),
    }
}

/// The wish after `last`, which is another one also for the same place.
fn next_open(last: Option<&ConversationOpen>, target: ConversationTabRequest) -> ConversationOpen {
    ConversationOpen {
        target,
        number: last.map_or(0, |last| last.number + 1),
    }
}

#[component]
pub fn CompletedTaskView(
    task: Shared<Task>,
    project_id: String,
    /// What the Description tab shows, for a task that has one.
    description: Option<Element>,
    #[props(default)] is_focused: bool,
) -> Element {
    let app = use_task_detail_app();
    let request = use_shown(&SESSIONS, task.id.clone(), |state, task_id| {
        let request = state.completed_view_request.clone();
        request.filter(|request| request.task_id == *task_id)
    });
    let mut selected_tab = use_signal(|| {
        request
            .as_ref()
            .map_or(CompletedTab::Summary, |request| request.tab)
    });
    let mut conversation = use_signal(|| {
        let target = request.as_ref()?.conversation_tab.clone()?;
        Some(next_open(None, target))
    });
    // The first drawing already shows what was asked for then.
    let is_applied = use_hook(|| Rc::new(Cell::new(request.is_some())));
    let mut open_conversation = move |target| {
        let next = next_open(conversation.peek().as_ref(), target);
        conversation.set(Some(next));
    };
    use_effect_on((request, task.id.clone()), {
        let replica = app.replica.clone();
        move |(request, task_id)| {
            let Some(request) = request else {
                return;
            };
            if !is_applied.replace(false) {
                selected_tab.set(request.tab);
                if let Some(target) = request.conversation_tab.clone() {
                    open_conversation(target);
                }
            }
            replica.set(|state| state.clear_completed_view_request(task_id));
        }
    });

    let report = use_task_report(&project_id, &task.id);
    let (changes, retry) = use_task_changes(&project_id, &task.id);
    let selected = selected_tab();
    let panel_ids = tab_ids(ID_PREFIX, tab_id(selected));
    let entity_id = completed_changes_entity_id(&task.id);
    let open_commit = use_callback({
        let (app, entity_id) = (app.clone(), entity_id.clone());
        move |commit: String| {
            app.sessions
                .set_changes_selected_commit(&entity_id, Some(&commit));
            selected_tab.set(CompletedTab::Changes);
        }
    });
    let open_file = use_callback(move |(path, newest_commit): OpenFile| {
        app.sessions
            .set_changes_selected_commit(&entity_id, newest_commit.as_deref());
        app.sessions
            .set_changes_selected_file(&entity_id, Some(&path), None);
        selected_tab.set(CompletedTab::Changes);
    });
    let show_conversation = use_callback(move |target: ConversationTabRequest| {
        open_conversation(target);
        selected_tab.set(CompletedTab::Conversation);
    });
    let git_totals = changes
        .changes
        .as_ref()
        .filter(|changes| changes.range.is_some())
        .and_then(|changes| changes.totals);
    let tabs: Vec<TabItem> = TABS
        .into_iter()
        .map(|tab| TabItem {
            id: tab_id(tab).to_owned(),
            label: tab_label(tab),
            ..TabItem::default()
        })
        .collect();
    let select = move |id: String| {
        if let Some(tab) = TABS.into_iter().find(|tab| tab_id(*tab) == id) {
            selected_tab.set(tab);
        }
    };
    let panel_class = match selected {
        CompletedTab::Changes | CompletedTab::Conversation => "flex min-h-0 flex-1 flex-col",
        _ => "min-h-0 flex-1 overflow-y-auto px-6 py-5",
    };
    let shows_report = matches!(selected, CompletedTab::Summary | CompletedTab::Usage);
    rsx! {
        div { class: "flex min-h-0 flex-1 flex-col", "data-testid": "completed-task-view",
            if let Some(report) = report.value.clone() {
                CompletedHeaderStrip { task: task.clone(), report, git_totals }
            }
            Tabs {
                tabs,
                selected_id: tab_id(selected),
                onselect: select,
                aria_label: t!("Completed task"),
                id_prefix: ID_PREFIX,
                test_id: "completed-task-tabs",
                fit: TabsFit::IconsThenScroll,
            }
            div {
                role: "tabpanel",
                id: panel_ids.panel_id,
                "aria-labelledby": panel_ids.tab_id,
                class: panel_class,
                "data-testid": "completed-panel-{tab_id(selected)}",
                if selected == CompletedTab::Description {
                    if let Some(description) = description {
                        div { class: "space-y-3", {description} }
                    } else {
                        div { class: "py-8 text-center text-sm text-fg-disabled", {t!("No description")} }
                    }
                }
                if selected == CompletedTab::Changes {
                    CompletedChangesTab {
                        task: task.clone(),
                        project_id: project_id.clone(),
                        is_focused,
                        changes: changes.clone(),
                        onretry: retry,
                    }
                }
                if selected == CompletedTab::Conversation {
                    CompletedConversationTab {
                        task_id: task.id.clone(),
                        project_id: project_id.clone(),
                        is_focused,
                        tab_request: conversation(),
                    }
                }
                if shows_report && report.is_loading {
                    ReportSkeleton {}
                }
                if shows_report && !report.is_loading && report.value.is_none() {
                    div { class: "py-8 text-center text-sm text-fg-disabled",
                        {t!("Could not read this task's record")}
                    }
                }
                if let Some(report) = report.value.clone().filter(|_| selected == CompletedTab::Summary) {
                    SummaryTab {
                        report,
                        project_id,
                        task_id: task.id.clone(),
                        task_changes: changes.changes,
                        task_changes_loading: changes.is_loading,
                        onopenconversation: show_conversation,
                        onopencommit: open_commit,
                        onopenfile: open_file,
                    }
                }
                if let Some(report) = report.value.filter(|_| selected == CompletedTab::Usage) {
                    UsageTab { report }
                }
            }
        }
    }
}

#[component]
fn ReportSkeleton() -> Element {
    rsx! {
        div { class: "flex flex-col gap-4", "data-testid": "completed-report-loading",
            for index in 0..2 {
                div {
                    key: "{index}",
                    class: "h-24 animate-pulse rounded-[10px] border border-edge bg-surface-hover/30",
                }
            }
        }
    }
}
