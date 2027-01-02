//! The bottom panel: a tab for each agent that runs in no window, and one for what all of them do.

use crate::shell_display_name::shell_display_name;
use crate::slugify::slugify;
use dioxus::prelude::*;
use indexmap::{IndexMap, IndexSet};
use kangentic_i18n::t;
use kangentic_shared_domain::js::first_units;
use kangentic_shared_types::{
    ACTIVITY_TAB, ActivityReason, ActivityState, Session, SessionDisplayState,
};
use kangentic_ui_board::activity::agent_wait::title_row_mark;
use kangentic_ui_board::activity::use_activity_reason_tip::use_activity_reason_tip;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::badges::isolated_badge::IsolatedBadge;
use kangentic_ui_common::marks::activity_mark::ActivityMark;
use kangentic_ui_hooks::reactive::{use_memo_with, use_store};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{ACTIVITY, CHEVRON_DOWN, CHEVRON_UP};
use kangentic_ui_stores_board::screen::{BOARD, SESSIONS, use_effect_on, use_shown};
use kangentic_ui_stores_board::sessions::{SessionState, shown_activity_session_id};
use kangentic_ui_stores_board::{Rows, Shared};
use kangentic_ui_utils_board::board::task_progress::{TaskProgressInputs, get_task_progress};
use kangentic_ui_utils_board::terminal::focused_sessions::{
    PanelSessionInput, derive_panel_session_id,
};
use kangentic_ui_utils_text::terminal::panel_sessions::{
    PanelSessionsInput, derive_panel_sessions,
};
use kangentic_ui_utils_text::terminal::terminal_force_collapse::PanelSessionCounts;

use crate::activity_log::ActivityLog;
use crate::context_bar::ContextBar;
use crate::terminal_tab::{TerminalTab, session_of};
use crate::terminals_page::use_terminals_page;

const TAB_SELECTED: &str = "bg-surface-raised text-fg";
const TAB_REST: &str = "text-fg-faint hover:text-fg-tertiary hover:bg-surface-raised/50";

fn tab_class(selected: bool) -> String {
    let look = if selected { TAB_SELECTED } else { TAB_REST };
    format!(
        "flex items-center gap-1.5 h-7 px-3 text-xs border-r border-edge transition-colors whitespace-nowrap {look}"
    )
}

/// The lists the panel's sessions come from. They compare by identity.
#[derive(Clone, PartialEq)]
struct PanelLists {
    sessions: Rows<Session>,
    dialog_session_ids: Shared<Vec<String>>,
    remote_detail_task_ids: Shared<Vec<String>>,
    mobile_terminal_streamed_session_ids: Shared<Vec<String>>,
}

/// The sessions of this project that run.
struct Panel {
    counts: PanelSessionCounts,
    /// Those a window shows.
    owned: IndexSet<String>,
    /// Those with a tab.
    visible: Vec<Shared<Session>>,
    /// Every session, as the functions that choose one take them.
    all: Vec<Session>,
}

fn panel_of(
    lists: &PanelLists,
    other_board_task_ids: &IndexSet<String>,
    current_project_id: Option<&str>,
) -> Panel {
    let all: Vec<Session> = lists
        .sessions
        .iter()
        .map(|session| Session::clone(session))
        .collect();
    let derived = derive_panel_sessions(&PanelSessionsInput {
        sessions: &all,
        current_project_id,
        dialog_session_ids: &lists.dialog_session_ids,
        remote_detail_task_ids: &lists.remote_detail_task_ids,
        mobile_terminal_streamed_session_ids: &lists.mobile_terminal_streamed_session_ids,
        other_board_task_ids: Some(other_board_task_ids),
    });
    let row = |visible: &&Session| {
        lists
            .sessions
            .iter()
            .find(|session| session.id == visible.id)
    };
    let counts = PanelSessionCounts {
        active_session_count: derived.active.len(),
        visible_session_count: derived.visible.len(),
    };
    let owned = derived.owned.iter().map(|id| (*id).to_owned()).collect();
    let visible = derived.visible.iter().filter_map(row).cloned().collect();
    Panel {
        counts,
        owned,
        visible,
        all,
    }
}

/// What the panel reads of the project that is open.
#[derive(Clone, PartialEq, Default)]
struct PanelProject {
    id: Option<String>,
    default_agent: Option<String>,
    is_on_host: bool,
}

#[component]
pub fn TerminalPanel(
    #[props(default)] collapsed: bool,
    #[props(default = true)] show_content: bool,
    ontogglecollapse: Option<EventHandler<()>>,
) -> Element {
    let page = use_terminals_page();
    let project = use_store(page.projects.store(), |state| {
        let project = state.current_project.as_ref();
        project.map_or_else(PanelProject::default, |project| PanelProject {
            id: Some(project.id.clone()),
            default_agent: Some(project.default_agent.clone()),
            is_on_host: project.remote.as_ref().is_some_and(Option::is_some),
        })
    });
    let lists = use_shown(&SESSIONS, (), |state, ()| PanelLists {
        sessions: state.sessions.clone(),
        dialog_session_ids: state.dialog_session_ids.clone(),
        remote_detail_task_ids: state.remote_detail_task_ids.clone(),
        mobile_terminal_streamed_session_ids: state.mobile_terminal_streamed_session_ids.clone(),
    });
    let active_session_id = use_shown(&SESSIONS, (), |state, ()| state.active_session_id.clone());
    let other_boards = use_shown(&BOARD, (), |board, ()| board.other_board_task_ids());
    let panel = use_memo_with(
        (lists, other_boards.clone(), project.id.clone()),
        |(lists, other_boards, project_id)| {
            Shared::new(panel_of(lists, other_boards, project_id.as_deref()))
        },
    );
    let visible_ids: Vec<String> = panel
        .visible
        .iter()
        .map(|session| session.id.clone())
        .collect();
    let session_activity = use_shown(&SESSIONS, visible_ids.clone(), |state, ids| {
        let activity = |id: &String| Some((id.clone(), *state.session_activity.get(id)?));
        ids.iter()
            .filter_map(activity)
            .collect::<IndexMap<String, ActivityState>>()
    });
    let show_activity_tab = !panel.visible.is_empty();
    let shown_id = if active_session_id.as_deref() == Some(ACTIVITY_TAB) && show_activity_tab {
        Some(ACTIVITY_TAB.to_owned())
    } else {
        derive_panel_session_id(&PanelSessionInput {
            active_session_id: active_session_id.as_deref(),
            sessions: &panel.all,
            current_project_id: project.id.as_deref(),
            session_activity: &session_activity,
            owned_session_ids: Some(&panel.owned),
            other_board_task_ids: Some(&other_boards),
            panel_shows_terminal: true,
        })
        .map(str::to_owned)
    };
    let is_detached = panel.counts.is_every_session_detached();
    let is_selection_detached = active_session_id
        .as_ref()
        .is_some_and(|id| panel.owned.contains(id))
        || is_detached;
    use_effect_on(
        (is_selection_detached, shown_id.clone(), active_session_id),
        {
            let page = page.clone();
            move |(is_selection_detached, shown_id, active_session_id)| {
                if !is_selection_detached && shown_id != active_session_id {
                    page.sessions
                        .set(|state| state.active_session_id.clone_from(shown_id));
                }
            }
        },
    );

    let tasks = use_shown(&BOARD, (), |board, ()| board.tasks.clone());
    let task_labels = use_memo_with((panel.clone(), tasks), |(panel, tasks)| {
        let label = |session: &Shared<Session>| {
            let task = tasks.iter().find(|task| task.id == session.task_id);
            let label = task.map_or_else(
                || first_units(&session.task_id, 8).to_owned(),
                |task| slugify(&task.title),
            );
            (session.id.clone(), label)
        };
        Shared::new(panel.visible.iter().map(label).collect::<IndexMap<_, _>>())
    });
    if panel.visible.is_empty() {
        return rsx! {
            div {
                "data-testid": "terminal-panel-empty",
                "data-state": if is_detached { "detached" } else { "no-sessions" },
                class: "h-full bg-surface",
            }
        };
    }

    let is_activity_active = shown_id.as_deref() == Some(ACTIVITY_TAB);
    let toggle_label = if collapsed {
        t!("Expand terminal panel")
    } else {
        t!("Collapse terminal panel")
    };
    let tab_label = |session: &Session| {
        let label = task_labels
            .get(&session.id)
            .filter(|label| !label.is_empty());
        label.map_or_else(
            || first_units(&session.task_id, 8).to_owned(),
            String::clone,
        )
    };
    let is_shown = |session: &&Shared<Session>| {
        shown_id.as_ref() == Some(&session.id) && !panel.owned.contains(&session.id)
    };
    let show_activity = {
        let page = page.clone();
        move |_: MouseEvent| {
            page.sessions
                .set(|state| state.active_session_id = Some(ACTIVITY_TAB.to_owned()));
        }
    };
    rsx! {
        div { class: "h-full flex flex-col bg-surface",
            div { class: "flex items-center border-b border-edge flex-shrink-0", "data-no-dismiss": "true",
                div { class: "flex items-center overflow-x-auto flex-shrink min-w-0",
                    if show_activity_tab {
                        button {
                            "data-testid": "terminal-activity-tab",
                            onclick: show_activity,
                            class: tab_class(is_activity_active),
                            Icon { icon: ACTIVITY, size: 12.0 }
                            {t!("Activity")}
                        }
                    }
                    for session in panel.visible.clone() {
                        SessionTab {
                            key: "{session.id}",
                            label: tab_label(&session),
                            selected: shown_id.as_ref() == Some(&session.id),
                            shell_name: shell_display_name(Some(&session.shell), project.is_on_host, page.platform()),
                            session,
                        }
                    }
                }
                if let Some(ontogglecollapse) = ontogglecollapse {
                    // The free part of the strip closes the panel too.
                    Tooltip {
                        label: toggle_label.clone(),
                        keys: "view.toggleTerminalPanel",
                        draw: move |tip: Vec<Attribute>| rsx! {
                            div {
                                role: "presentation",
                                class: "flex-1 self-stretch cursor-pointer hover:bg-surface-raised/30 transition-colors",
                                onclick: move |_| ontogglecollapse.call(()),
                                ..tip,
                            }
                        },
                    }
                }
                if let Some(ontogglecollapse) = ontogglecollapse {
                    Tooltip {
                        label: toggle_label.clone(),
                        keys: "view.toggleTerminalPanel",
                        draw: move |tip: Vec<Attribute>| rsx! {
                            button {
                                onclick: move |_| ontogglecollapse.call(()),
                                class: "flex items-center justify-center h-7 px-2 text-fg-faint hover:text-fg-tertiary transition-colors flex-shrink-0",
                                "aria-label": toggle_label.clone(),
                                ..tip,
                                if collapsed {
                                    Icon { icon: CHEVRON_UP, size: 16.0 }
                                } else {
                                    Icon { icon: CHEVRON_DOWN, size: 16.0 }
                                }
                            }
                        },
                    }
                }
            }
            if show_content {
                div { class: "flex-1 min-h-0 relative",
                    // The log stays in the page while a terminal is shown.
                    if show_activity_tab {
                        div {
                            display: if is_activity_active { "block" } else { "none" },
                            class: "absolute inset-0",
                            ActivityLog {
                                active: is_activity_active,
                                session_ids: visible_ids,
                                task_labels: task_labels.clone(),
                            }
                        }
                    }
                    for session in panel.visible.iter().filter(is_shown).cloned() {
                        div {
                            key: "{session.id}",
                            "data-testid": "terminal-session-pane",
                            "data-session-id": "{session.id}",
                            class: "absolute inset-0",
                            "data-no-dismiss": "true",
                            TerminalTab {
                                session_id: session.id.clone(),
                                task_id: session.task_id.clone(),
                                active: true,
                                // A window took the one that was chosen, and this is only what is left. One that the
                                // user chose is built at once.
                                steps_back: is_selection_detached,
                            }
                        }
                    }
                }
                if let Some(session_id) = shown_id.clone().filter(|id| !id.is_empty() && id != ACTIVITY_TAB) {
                    ContextBar { session_id, agent_fallback: project.default_agent.clone() }
                }
            }
        }
    }
}

/// What a tab says of its agent.
#[derive(Clone, PartialEq)]
struct TabFacts {
    display_state: SessionDisplayState,
    reason: Option<Shared<ActivityReason>>,
}

/// `useTaskProgress` of a session, and why the agent does what it does.
fn tab_facts(state: &SessionState, task_id: &str, session_id: &str) -> TabFacts {
    let shown_id = shown_activity_session_id(state, task_id, Some(session_id));
    let indexed = state.session_by_task_id.get(task_id);
    let session = indexed
        .filter(|session| session.id == session_id)
        .or_else(|| session_of(state, session_id));
    TabFacts {
        display_state: get_task_progress(TaskProgressInputs {
            session: session.map(|session| &**session),
            usage: state.session_usage.get(session_id).map(|usage| &**usage),
            activity: shown_id.and_then(|id| state.session_activity.get(id).copied()),
            spawn_progress_label: state.spawn_progress.get(task_id).map(String::as_str),
        }),
        reason: shown_id.and_then(|id| state.session_activity_reason.get(id).cloned()),
    }
}

/// `useTaskProgress` of the session a task has now. A menu acts on that one.
pub(crate) fn task_display_state(state: &SessionState, task_id: &str) -> SessionDisplayState {
    if let Some(session) = state.session_by_task_id.get(task_id) {
        return tab_facts(state, task_id, &session.id).display_state;
    }
    get_task_progress(TaskProgressInputs {
        session: None,
        usage: None,
        activity: None,
        spawn_progress_label: state.spawn_progress.get(task_id).map(String::as_str),
    })
}

#[component]
fn SessionTab(
    session: Shared<Session>,
    label: String,
    selected: bool,
    shell_name: String,
) -> Element {
    let page = use_terminals_page();
    let of = (session.task_id.clone(), session.id.clone());
    let facts = use_shown(&SESSIONS, of, |state, (task_id, session_id)| {
        tab_facts(state, task_id, session_id)
    });
    let mark = title_row_mark(&facts.display_state, facts.reason.as_deref(), false);
    let tip = use_activity_reason_tip(facts.reason.as_deref(), mark.is_idle, mark.is_thinking);
    let tip_label = if tip.tip_text.is_empty() {
        shell_name
    } else {
        format!("{}\n{shell_name}", tip.tip_text)
    };
    let is_isolated = session
        .isolated_swimlane_id
        .as_ref()
        .is_some_and(Option::is_some);
    let name = tip.accessible_name;
    rsx! {
        Tooltip {
            label: tip_label,
            icon: tip.icon,
            draw: move |tip: Vec<Attribute>| {
                let (chosen, opened) = (session.clone(), session.clone());
                let (page, opens) = (page.clone(), page.clone());
                rsx! {
                    button {
                        "data-testid": "terminal-session-tab",
                        "data-session-id": "{session.id}",
                        onclick: move |_| page.session_replica.select_active_session(Some(&chosen.id)),
                        ondoubleclick: move |_| opens.open_detail(&opened.task_id, false),
                        class: tab_class(selected),
                        ..tip,
                        ActivityMark {
                            mark: mark.mark,
                            size: 14.0,
                            class: "{mark.tone_class} shrink-0",
                            label: name.clone(),
                        }
                        {label.clone()}
                        if is_isolated {
                            IsolatedBadge { "data-testid": "terminal-tab-isolated-badge" }
                        }
                    }
                }
            },
        }
    }
}
