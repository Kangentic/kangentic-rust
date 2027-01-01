//! What a task's window shows under its header: `TaskDetailBody.tsx`.
//!
//! The agent's terminal with one panel beside it, or what stands there while no agent runs. The Browser pane has a
//! place of its own in that row. While the window keeps the pane, only attributes of that place change, because a
//! page is lost when its element is taken away or moved.

pub mod description_content;
pub mod handoff_timeline;
pub mod image_preview_overlay;
pub mod queued_placeholder;
pub mod task_detail_edit_form;
pub mod use_attachments;
pub mod use_branch_config;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::pop_out::shell_pop_out_params;
use kangentic_shared_types::{
    BrowserPaneVisibility, OrUnknown, PopOutDescriptor, PopOutTaskParams, ShellPaneOwner,
    StartBlockedReason, SuspendedBy, SwimlaneRole, Task,
};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::backlog::task_pills::TaskPills;
use kangentic_ui_common::dialogs::attachment_chip_strip::{
    AttachmentChipItem, AttachmentChipStrip,
};
use kangentic_ui_common::dialogs::attachment_utils::is_image_media_type;
use kangentic_ui_common::failures::panel_error_boundary::PanelErrorBoundary;
use kangentic_ui_common::overlays::launch_overlay::LaunchOverlay;
use kangentic_ui_common::page::use_element_ref;
use kangentic_ui_common::text::markdown_renderer::MarkdownRenderer;
use kangentic_ui_hooks::agents::use_agent_drive_veil::use_agent_drive_veil;
use kangentic_ui_hooks::reactive::{Live, use_live, use_store};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{LOADER_CIRCLE, PLAY, ROTATE_CCW};
use kangentic_ui_stores::Shared;
use kangentic_ui_stores_board::screen::{SESSIONS, use_effect_on, use_shown};
use kangentic_ui_stores_board::sessions::{
    PaneViewMode, select_shell_pane_open, select_shell_pane_session,
};
use kangentic_ui_utils_board::board::task_progress::{
    SessionDisplayKind, TaskDetailSurface, task_detail_surface_for,
};

use crate::app::use_task_detail_app;
use crate::completed::completed_task_view::CompletedTaskView;
use crate::elsewhere::{
    ChangesSplit, TaskBrowserPane, TaskChangesPanel, TaskShellPane, TaskSplitResize, TaskTerminal,
};
use crate::task_detail_body::description_content::task_has_description_content;
use crate::task_detail_body::queued_placeholder::QueuedPlaceholder;
use crate::task_detail_body::use_attachments::AttachmentWithPreview;
use crate::task_detail_host::use_task_detail_host;

/// How long the terminal takes to come or to go when a panel takes the whole row or gives it back.
const EXPAND_MS: u32 = 260;

/// What the button that pauses or resumes does right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PendingAction {
    Pausing,
    Resuming,
}

/// The terminal's way to its new width. It stands at its old width for one frame, so that the page has something
/// to move.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Move {
    is_expanding: bool,
    runs: bool,
}

/// What of the stores the body reads.
#[derive(Debug, Clone, PartialEq)]
struct Panels {
    changes_mode: PaneViewMode,
    shell_wanted: bool,
    shell_session_id: Option<String>,
    shell_mode: PaneViewMode,
    spawn_label: Option<String>,
    browser_held: bool,
}

/// Where the row has its edge, as a style. `None` when the main part has the row to itself.
fn basis(is_shared: bool, ratio: f64) -> Option<String> {
    is_shared.then(|| format!("{}%", ratio * 100.0))
}

/// The task's text, its labels and its files.
#[component]
fn Description(
    task: Shared<Task>,
    attachments: Vec<AttachmentWithPreview>,
    onpreview: EventHandler<AttachmentWithPreview>,
    onopenexternal: EventHandler<AttachmentWithPreview>,
) -> Element {
    let colors = use_task_detail_host().config.label_colors.clone();
    let chips = attachments.iter().map(|attachment| AttachmentChipItem {
        id: attachment.file.id.clone(),
        filename: attachment.file.filename.clone(),
        media_type: attachment.file.media_type.clone(),
        preview_url: attachment.preview_url.clone(),
    });
    let chips = chips.collect::<Vec<_>>();
    let open = move |id: String| {
        let attachment = attachments
            .iter()
            .find(|attachment| attachment.file.id == id);
        let Some(attachment) = attachment.cloned() else {
            return;
        };
        if is_image_media_type(&attachment.file.media_type) {
            onpreview.call(attachment);
        } else {
            onopenexternal.call(attachment);
        }
    };
    rsx! {
        if !task.description.is_empty() {
            MarkdownRenderer { content: task.description.clone() }
        }
        if task.priority > 0.0 || !task.labels.is_empty() {
            TaskPills { priority: task.priority.as_i64().unwrap_or_default(), labels: task.labels.clone(), label_colors: colors }
        }
        AttachmentChipStrip { attachments: chips, onopen: open }
    }
}

/// The edge between the two parts of the row.
#[component]
fn SplitDivider(split: TaskSplitResize) -> Element {
    rsx! {
        Tooltip {
            label: t!("Drag to resize"),
            draw: move |tip: Vec<Attribute>| rsx! {
                div {
                    onmousedown: move |event| split.onresizestart.call(event),
                    "data-testid": "task-detail-split-divider",
                    role: "separator",
                    "aria-orientation": "vertical",
                    class: "group relative z-10 w-1 -mx-0.5 flex-shrink-0 cursor-col-resize",
                    ..tip,
                    span { class: "absolute inset-y-0 -inset-x-1" }
                    span {
                        class: "absolute inset-0 transition-colors",
                        class: if split.is_resizing { "bg-accent/60" } else { "group-hover:bg-accent/40" },
                    }
                }
            },
        }
    }
}

/// The agent's terminal. Another session gets another one.
#[component]
fn AgentTerminal(terminal: TaskTerminal) -> Element {
    use_task_detail_app().elsewhere.terminal(terminal)
}

/// The body of a task's window.
///
/// `retained_project_id` is the task's project when the window is kept for a project that is not open.
/// `dormant` says that the window is kept but not shown, and without a word it is so when it is retained. `parked`
/// says that the person closed it. `concealed` says that the edit form is over it.
#[component]
pub fn TaskDetailBody(
    task: Shared<Task>,
    is_focused: bool,
    is_archived: bool,
    is_in_todo: bool,
    is_in_done: bool,
    lane_role: Option<SwimlaneRole>,
    has_session_context: bool,
    session_id: Option<String>,
    display_kind: SessionDisplayKind,
    is_suspended: bool,
    suspended_by: Option<OrUnknown<SuspendedBy>>,
    start_blocked_reason: Option<OrUnknown<StartBlockedReason>>,
    toggling: bool,
    pending_action: Option<PendingAction>,
    pending_command_label: Option<String>,
    saved_attachments: Vec<AttachmentWithPreview>,
    onpreview: EventHandler<AttachmentWithPreview>,
    onopenexternal: EventHandler<AttachmentWithPreview>,
    ontoggle: EventHandler<()>,
    changes_open: bool,
    project_path: String,
    #[props(default)] resume_failed: bool,
    resume_error: Option<String>,
    onresetsession: Option<EventHandler<()>>,
    browser_open: bool,
    #[props(default)] description_peek_open: bool,
    retained_project_id: Option<String>,
    dormant: Option<bool>,
    #[props(default)] parked: bool,
    #[props(default)] concealed: bool,
    link_browser: Option<Callback<String>>,
) -> Element {
    let app = use_task_detail_app();
    let host = use_task_detail_host();
    let dormant = dormant.unwrap_or(retained_project_id.is_some());
    // The task's own project. For a retained window the host has the open one.
    let pane_project_id = retained_project_id.unwrap_or_else(|| host.project_id.clone());
    let params_in = |project_id: &str| PopOutTaskParams {
        task_id: task.id.clone(),
        project_id: project_id.to_owned(),
    };
    let shell_owner = ShellPaneOwner::Task {
        task_id: task.id.clone(),
    };
    let shell_params = shell_pop_out_params(&pane_project_id, &shell_owner);
    let windows = [
        PopOutDescriptor::Browser(params_in(&pane_project_id)),
        PopOutDescriptor::Changes(params_in(&host.project_id)),
        PopOutDescriptor::Shell(shell_params.clone()),
    ];
    let [browser_is_out, changes_are_out, shell_is_out] =
        use_store(&app.pages.pop_outs, move |state| {
            windows.each_ref().map(|window| state.is_open(window))
        });
    let panels = use_shown(
        &SESSIONS,
        (task.id.clone(), pane_project_id.clone(), shell_owner),
        |state, (task_id, project_id, owner)| {
            let project_id = Some(project_id.as_str()).filter(|id| !id.is_empty());
            let changes_mode = state
                .changes_view_mode
                .get(task_id)
                .and_then(OrUnknown::known);
            let shell = select_shell_pane_session(&state.sessions, project_id, Some(owner));
            Panels {
                changes_mode: changes_mode.unwrap_or(PaneViewMode::Split),
                shell_wanted: select_shell_pane_open(state, project_id, owner),
                shell_session_id: shell.map(|session| session.id.clone()),
                shell_mode: state
                    .shell_view_mode
                    .get(task_id)
                    .copied()
                    .unwrap_or(PaneViewMode::Split),
                spawn_label: state.spawn_progress.get(task_id).cloned(),
                browser_held: state.browser_held_tasks.contains(task_id),
            }
        },
    );
    let container = use_element_ref();
    let split = app.elsewhere.use_task_split_resize(&task.id, &container);

    // One panel at a time. One that has a window of its own does not show here too.
    let shows_browser = browser_open && !browser_is_out;
    let keeps_browser = !browser_open && panels.browser_held && !browser_is_out;
    let drives_browser =
        use_agent_drive_veil(session_id.as_deref(), false).visible && shows_browser;
    let shows_changes = changes_open && !shows_browser && !changes_are_out;
    let shows_shell = panels.shell_wanted
        && panels.shell_session_id.is_some()
        && !shows_browser
        && !shows_changes
        && !shell_is_out;
    let has_right_panel = shows_changes || shows_browser || shows_shell || description_peek_open;
    let shows_description =
        description_peek_open && !shows_browser && !shows_changes && !shows_shell;
    // The changes and the shell share a place, and either can take the whole row.
    let has_side_panel = shows_changes || shows_shell;
    let side_panel_expanded = shows_changes && panels.changes_mode == PaneViewMode::Expanded
        || shows_shell && panels.shell_mode == PaneViewMode::Expanded;

    // The terminal takes its new size before the page is painted.
    use_effect_on((has_right_panel, side_panel_expanded), {
        let elsewhere = app.elsewhere.clone();
        move |_| elsewhere.schedule_window_terminal_resize()
    });
    // Only a click starts it, so a window that comes back expanded does not move.
    let moves = use_hook(Live::<Option<Move>>::default);
    let current_move = use_live(&moves);
    let settled = use_hook(Live::<u32>::default);
    let settle_count = use_live(&settled);
    use_effect_on(current_move, {
        let (app, moves, settled) = (app.clone(), moves.clone(), settled.clone());
        move |current| {
            let current = (*current)?;
            if !current.runs {
                let run = move || {
                    moves.set(|moves| {
                        if let Some(moves) = &mut moves.0 {
                            moves.runs = true;
                        }
                    });
                };
                return Some(app.page.next_frame(Box::new(run)));
            }
            let elsewhere = app.elsewhere.clone();
            // A timer, because without animations the page never says that a movement ended.
            Some(app.after(EXPAND_MS, move || {
                moves.set(|moves| moves.0 = None);
                settled.set(|count| count.0 += 1);
                elsewhere.schedule_window_terminal_resize();
            }))
        }
    });
    let start_move = move |is_expanding: bool| {
        moves.set(|moves| {
            moves.0 = Some(Move {
                is_expanding,
                runs: false,
            });
        });
        if is_expanding {
            PaneViewMode::Expanded
        } else {
            PaneViewMode::Split
        }
    };
    let move_changes = use_callback({
        let (app, task_id, start_move) = (app.clone(), task.id.clone(), start_move.clone());
        move |is_expanding| {
            let mode = start_move(is_expanding);
            app.sessions.set_changes_view_mode(&task_id, mode);
        }
    });
    let move_shell = use_callback({
        let (app, task_id) = (app.clone(), task.id.clone());
        move |is_expanding| {
            let mode = start_move(is_expanding);
            drop(
                app.replica
                    .set(|state| state.set_shell_view_mode(&task_id, mode)),
            );
        }
    });
    let expand_changes = use_callback(move |()| move_changes.call(true));
    let collapse_changes = use_callback(move |()| move_changes.call(false));
    let expand_shell = use_callback(move |()| move_shell.call(true));
    let collapse_shell = use_callback(move |()| move_shell.call(false));

    let description = {
        let (task, attachments) = (task.clone(), saved_attachments.clone());
        move || {
            rsx! {
                Description { task: task.clone(), attachments: attachments.clone(), onpreview, onopenexternal }
            }
        }
    };
    if is_archived {
        let has_content = task_has_description_content(&task, saved_attachments.len());
        return rsx! {
            CompletedTaskView {
                task,
                project_id: pane_project_id,
                description: has_content.then(description),
                is_focused,
            }
        };
    }

    let description_panel = || {
        rsx! {
            div { class: "h-full overflow-y-auto px-4 py-3 space-y-2", "data-testid": "task-detail-description-panel",
                {description()}
            }
        }
    };
    // The shell goes on while the agent is paused or waits, so every layout that has the changes has it too.
    let side_panel = || {
        if shows_changes {
            let params = params_in(&host.project_id);
            let base_branches = [
                task.base_branch.as_deref(),
                Some(host.config.default_base_branch.as_str()),
            ];
            let base_branch = base_branches
                .into_iter()
                .flatten()
                .find(|branch| !branch.is_empty());
            let panel = app.elsewhere.changes_panel(TaskChangesPanel {
                entity_id: task.id.clone(),
                is_focused,
                scroll_key: task.id.clone(),
                project_path: project_path.clone(),
                worktree_path: task.worktree_path.clone(),
                base_branch: base_branch.unwrap_or("main").to_owned(),
                task: task.clone(),
                pop_out_params: (!host.project_id.is_empty()).then_some(params),
                completed_changes: None,
                split: Some(ChangesSplit {
                    mode: panels.changes_mode,
                    onexpand: expand_changes,
                    oncollapse: collapse_changes,
                    settle_count,
                    showing: !dormant,
                }),
            });
            return rsx! {
                PanelErrorBoundary { panel: "Changes panel", message: t!("Failed to load the Changes panel"), {panel} }
            };
        }
        let session_id = panels.shell_session_id.clone().filter(|_| !dormant);
        let Some(session_id) = session_id else {
            return VNode::empty();
        };
        app.elsewhere.shell_pane(TaskShellPane {
            session_id,
            mode: panels.shell_mode,
            onexpand: expand_shell,
            oncollapse: collapse_shell,
            pop_out_params: (!pane_project_id.is_empty()).then(|| shell_params.clone()),
        })
    };
    // For the layouts with no Browser pane, which needs a running agent.
    let side_panel_element = || {
        rsx! {
            if has_side_panel {
                div {
                    class: "flex-1 min-h-0 min-w-0 overflow-hidden",
                    class: if !side_panel_expanded { "border-l border-edge" },
                    "data-testid": "task-detail-side-panel",
                    div { class: "h-full", {side_panel()} }
                }
            }
        }
    };
    // Keeps the pointer over the page itself, and not over a terminal or a page inside it.
    let resize_overlay = rsx! {
        if split.is_resizing {
            div { class: "fixed inset-0 z-50 cursor-col-resize" }
        }
    };

    let surface = task_detail_surface_for(display_kind, lane_role);
    let has_session = session_id.as_ref().is_some_and(|id| !id.is_empty());
    if let Some(session_id) = session_id
        .clone()
        .filter(|_| has_session && surface == TaskDetailSurface::Terminal)
    {
        // The terminal stays until it has shrunk to nothing.
        let has_terminal =
            !side_panel_expanded || current_move.is_some_and(|current| current.is_expanding);
        let terminal_basis = match current_move {
            Some(current) if current.is_expanding == current.runs => Some("0%".to_owned()),
            Some(_) => basis(true, split.ratio),
            None => basis(has_right_panel, split.ratio),
        };
        let visibility = if parked {
            BrowserPaneVisibility::Parked
        } else if shows_browser && !concealed {
            BrowserPaneVisibility::Showing
        } else {
            BrowserPaneVisibility::Hidden
        };
        let terminal = TaskTerminal {
            session_id: session_id.clone(),
            task_id: task.id.clone(),
            link_browser,
        };
        let terminals = if dormant { Vec::new() } else { vec![terminal] };
        return rsx! {
            div { onmounted: move |event| container.keep(&event), class: "relative flex-1 min-h-0 flex",
                if has_terminal {
                    div {
                        class: if has_right_panel || current_move.is_some() { "flex-shrink-0 flex-grow-0" } else { "flex-1" },
                        class: "min-h-0 relative overflow-hidden",
                        class: if current_move.is_some() { "transition-[flex-basis] duration-200 ease-out motion-reduce:transition-none [.no-motion_&]:transition-none" },
                        flex_basis: terminal_basis,
                        div { "data-testid": "task-detail-terminal-dim", class: "absolute inset-0",
                            // A window that is kept but not shown needs no terminal.
                            for terminal in terminals {
                                AgentTerminal { key: "{terminal.session_id}", terminal }
                            }
                        }
                    }
                }
                if has_right_panel && !side_panel_expanded {
                    SplitDivider { split }
                }
                // One element, whether the pane shows or is kept out of sight. Out of sight it has the size it
                // would show at and no opacity. Hidden in any other way, the page in it would stop drawing.
                if shows_browser || keeps_browser {
                    div {
                        "data-testid": if shows_browser { "task-detail-right-panel" } else { "task-detail-browser-held" },
                        class: if !shows_browser {
                            "absolute inset-y-0 right-0 min-w-0 overflow-hidden opacity-0 pointer-events-none"
                        } else if drives_browser {
                            "flex-1 min-h-0 min-w-0 overflow-hidden transition-colors border-l border-accent"
                        } else {
                            "flex-1 min-h-0 min-w-0 overflow-hidden transition-colors border-l border-edge"
                        },
                        width: if !shows_browser { "{(1.0 - split.ratio) * 100.0}%" },
                        "aria-hidden": if !shows_browser { "true" },
                        "inert": if !shows_browser { "" },
                        div { class: "h-full",
                            {
                                app.elsewhere
                                    .browser_pane(TaskBrowserPane {
                                        session_id: session_id.clone(),
                                        task_id: task.id.clone(),
                                        cwd: task.worktree_path.clone().unwrap_or_else(|| project_path.clone()),
                                        project_id: Some(pane_project_id.clone()).filter(|id| !id.is_empty()),
                                        visibility,
                                    })
                            }
                        }
                    }
                }
                if !shows_browser && (has_side_panel || description_peek_open) {
                    div {
                        "data-testid": "task-detail-right-panel",
                        class: "flex-1 min-h-0 min-w-0 overflow-hidden transition-colors border-edge",
                        class: if !side_panel_expanded { "border-l" },
                        div { class: "h-full",
                            if has_side_panel {
                                {side_panel()}
                            } else {
                                {description_panel()}
                            }
                        }
                    }
                }
                {resize_overlay}
            }
            {app.elsewhere.context_bar(&session_id, host.default_agent.as_deref())}
        };
    }

    if surface == TaskDetailSurface::QueuedPlaceholder {
        return rsx! {
            div { onmounted: move |event| container.keep(&event), class: "flex-1 min-h-0 flex",
                if !side_panel_expanded {
                    div {
                        class: if has_side_panel { "flex-shrink-0 flex-grow-0" } else { "flex-1" },
                        class: "min-w-0 min-h-0 flex overflow-hidden",
                        flex_basis: basis(has_side_panel, split.ratio),
                        QueuedPlaceholder { session_id }
                    }
                }
                if has_side_panel && !side_panel_expanded {
                    SplitDivider { split }
                }
                {side_panel_element()}
                {resize_overlay}
            }
            {app.elsewhere.queued_context_bar(&task)}
        };
    }

    // The worktree is made or the agent starts, and there is no session yet.
    if surface == TaskDetailSurface::LaunchOverlay {
        return rsx! {
            div { onmounted: move |event| container.keep(&event), class: "flex-1 min-h-0 flex",
                div {
                    class: if shows_description { "flex-shrink-0 flex-grow-0" } else { "flex-1" },
                    class: "min-h-0 relative overflow-hidden",
                    flex_basis: basis(shows_description, split.ratio),
                    LaunchOverlay { label: panels.spawn_label.clone().unwrap_or_else(|| t!("Starting agent...")) }
                }
                if shows_description {
                    SplitDivider { split }
                    div { class: "flex-1 min-h-0 min-w-0 overflow-hidden border-l border-edge",
                        div { class: "h-full", {description_panel()} }
                    }
                }
                {resize_overlay}
            }
            {app.elsewhere.pre_spawn_context_bar(&task.id)}
        };
    }

    // The core refuses to resume a task in To Do or Done in its place, so the window does not offer it.
    if (is_suspended || toggling) && !is_in_todo && !is_in_done {
        if let Some(label) = pending_command_label.filter(|label| !label.is_empty()) {
            return rsx! {
                div { class: "flex-1 min-h-0 flex",
                    if !side_panel_expanded {
                        div {
                            class: if has_side_panel { "w-1/2" } else { "flex-1" },
                            class: "min-h-0 relative",
                            LaunchOverlay { label }
                        }
                    }
                    {side_panel_element()}
                }
                {app.elsewhere.pre_spawn_context_bar(&task.id)}
            };
        }
        let label = match pending_action {
            _ if !toggling => t!("Resume session"),
            Some(PendingAction::Pausing) => t!("Pausing agent..."),
            _ => t!("Resuming agent..."),
        };
        // A failed resume and a start that was blocked have words of their own.
        let note = suspended_by
            .filter(|_| !toggling && !resume_failed && start_blocked_reason.is_none())
            .and_then(|by| match by.known() {
                Some(SuspendedBy::User | SuspendedBy::LowMemory) => {
                    Some(t!("Stays paused until resumed."))
                }
                Some(SuspendedBy::Auto) => Some(t!("Paused while idle.")),
                _ => None,
            });
        return rsx! {
            div { class: "flex-1 min-h-0 flex",
                if !side_panel_expanded {
                    div {
                        class: if has_side_panel { "w-1/2" } else { "flex-1" },
                        class: "flex flex-col items-center justify-center gap-3 bg-surface/50",
                        button {
                            onclick: move |_| ontoggle.call(()),
                            disabled: toggling,
                            class: "flex items-center gap-2.5 px-6 py-3 rounded-lg bg-accent/20 border border-accent/40 text-base text-accent-fg hover:bg-accent/30 transition-colors disabled:opacity-50",
                            if toggling {
                                Icon { icon: LOADER_CIRCLE, size: 16.0, class: "animate-spin" }
                            } else {
                                Icon { icon: PLAY, size: 16.0 }
                            }
                            {label}
                        }
                        if let Some(note) = note {
                            p { class: "text-xs text-fg-muted text-center max-w-sm", "data-testid": "task-detail-pause-note", {note} }
                        }
                        if let Some(onreset) = onresetsession.filter(|_| resume_failed) {
                            div { class: "flex flex-col items-center gap-2 mt-1",
                                p { class: "text-xs text-fg-muted text-center max-w-sm",
                                    {resume_error.filter(|error| !error.is_empty()).unwrap_or_else(|| t!("Session could not be resumed."))}
                                }
                                button {
                                    onclick: move |_| onreset.call(()),
                                    class: "flex items-center gap-2 px-4 py-2 rounded-lg text-xs text-fg-muted hover:text-fg hover:bg-surface-hover border border-edge-input transition-colors",
                                    Icon { icon: ROTATE_CCW, size: 14.0 }
                                    {t!("Reset session")}
                                }
                            }
                        }
                    }
                }
                {side_panel_element()}
            }
            {app.elsewhere.pre_spawn_context_bar(&task.id)}
        };
    }

    // No agent, but the changes or the shell are open.
    if has_side_panel {
        return rsx! {
            div { class: "flex-1 min-h-0 flex",
                if !side_panel_expanded {
                    div { class: "w-1/2 min-h-0 overflow-y-auto",
                        if task.description.is_empty() {
                            div { class: "flex items-center justify-center h-full text-fg-disabled text-sm p-8", {t!("No active session")} }
                        } else {
                            div { class: "px-4 py-4 space-y-2", {description()} }
                        }
                    }
                }
                {side_panel_element()}
            }
            {app.elsewhere.pre_spawn_context_bar(&task.id)}
        };
    }

    if task.description.is_empty() && saved_attachments.is_empty() {
        return rsx! {
            div { class: "flex-1 flex items-center justify-center text-fg-disabled text-sm p-8",
                {t!("No active session. Drag this task into a column that starts an agent.")}
            }
            {app.elsewhere.pre_spawn_context_bar(&task.id)}
        };
    }

    // The description, or for a moment nothing, when the agent's session has not come yet. The empty box keeps the
    // bar at the bottom.
    let has_content = task_has_description_content(&task, saved_attachments.len());
    rsx! {
        if has_content && !has_session_context {
            div { class: "px-4 py-3 border-b border-edge flex-shrink-0 space-y-2", {description()} }
        }
        div { class: "flex-1" }
        {app.elsewhere.pre_spawn_context_bar(&task.id)}
    }
}
