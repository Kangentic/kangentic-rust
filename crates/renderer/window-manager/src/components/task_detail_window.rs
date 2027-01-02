//! A task in a window: its title bar, its body or its edit form, the panels beside and over them, the keys, and what
//! it asks before it closes.
//!
//! The parts are of other crates. What this one decides is which of them shows, and what each does to the others.

mod body_view;
mod edits;
mod keys;
mod links;
mod questions;
mod title_bar;

use std::cell::Cell;
use std::rc::Rc;

use dioxus::core::queue_effect;
use dioxus::prelude::*;
use futures_util::FutureExt;
use kangentic_i18n::t;
use kangentic_shared_types::{
    BoardConfigGetShortcutsResultItem, BrowserCrashKind, PopOutDescriptor, PopOutTaskDetailParams,
    PopOutTaskParams, SessionDisplayState, SessionTarget, ShellPaneOwner, SwimlaneRole, Task,
};
use kangentic_ui_artifacts::artifacts::view::artifacts_view::ArtifactsViewMotion;
use kangentic_ui_board::browser_page::BrowserPage;
use kangentic_ui_common::dialogs::dialog_footer_actions::DialogFooterActions;
use kangentic_ui_common::outside::use_outside;
use kangentic_ui_common::page::{self, WebEvent, use_element_ref};
use kangentic_ui_hooks::agents::use_agent_drive_veil::use_agent_drive_veil;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_hooks::use_link_opener::Links;
use kangentic_ui_kit::icon::TRASH_2;
use kangentic_ui_kit::{INERT, Icon};
use kangentic_ui_pop_out::pop_out_button::PopOutButton;
use kangentic_ui_pop_out::pop_out_window_controls::os_title_bar_class;
use kangentic_ui_stores::sessions::SessionState;
use kangentic_ui_stores_board::board::{board_id_of_lane, move_targets_of};
use kangentic_ui_stores_board::screen::{Screens, use_effect_on};
use kangentic_ui_stores_board::sessions::{TaskRequest, select_shell_pane_open};
use kangentic_ui_stores_board::{MoveTargets, Shared, Subscription, lanes_on_same_board};
use kangentic_ui_task_detail::app::use_task_detail_app;
use kangentic_ui_task_detail::opening::open_task_pop_out::open_task_pop_out;
use kangentic_ui_task_detail::use_task_actions::{
    AfterSave, TaskActions, TaskActionsInput, TaskForm,
};
use kangentic_ui_task_detail::use_task_session_state::TaskSessionInput;
use kangentic_ui_task_detail::{
    AttachmentWithPreview, ColumnStepDirection, TaskDetailBody, TaskDetailEditForm,
    TaskDetailHeader, TaskDetailHost, adjacent_swimlane, task_has_description_content,
    use_attachments, use_branch_config, use_copy_display_id, use_task_actions,
    use_task_detail_host, use_task_session_state,
};
use kangentic_ui_utils_board::board::task_progress::{
    SessionDisplayKind, TaskDetailSurface, TaskProgressInputs, get_task_progress,
    opens_on_edit_form, task_detail_surface_for,
};
use kangentic_ui_utils_board::terminal::terminal_arrival_focus::focus_is_in_typing_surface;
use kangentic_ui_utils_text::tasks::template_vars::{ShortcutContext, resolve_shortcut_command};
use kangentic_window_api::messages::{shell, window as system_window};
use wasm_bindgen::JsCast;

use self::body_view::{BodyView, ClosingView};
use self::edits::{SaveBlocks, auto_save, is_edit_dirty};
use self::keys::{KeyActions, TakenKeys, use_escape, use_task_window_keys};
use self::links::{LinkPlace, open_in_pop_out, use_task_link_browser};
use self::questions::{UnsavedAnswers, questions};
use self::title_bar::EditTitleBar;
use super::task_panels::{TaskPanel, TaskPanels, WindowNow};
use super::title_bar_press::is_interactive;
use super::unsaved_edits::{Leaving, UnsavedEdits};
use crate::app::use_windows_app;
use crate::context::use_window_manager;
use crate::dnd::gesture_page::{GesturePage, change_layout};
use crate::dnd::snap_keys::snap_window_by_key;
use crate::dnd::snap_zones::SnapDirection;
use crate::store::types::WindowState;
use crate::views::{ArtifactsViewInput, TaskWorkflowPanelInput};

/// The terminal of the task's own agent, never the shell's or a drawer's.
const AGENT_TERMINAL_INPUT: &str =
    "[data-testid=\"task-detail-terminal-dim\"] .xterm-helper-textarea";

/// What the window shows of the task's session and its panels.
#[derive(Clone, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is one flag of the store"
)]
struct Seen {
    session_id: Option<String>,
    pending_command_label: Option<String>,
    is_changes_open: bool,
    is_browser_open: bool,
    is_artifacts_open: bool,
    is_shell_open: bool,
    /// The page of the task's browser, in this window or out of sight.
    is_browser_alive: bool,
    browser_crash: Option<BrowserCrashKind>,
    is_page_live: bool,
    is_page_driven_out_of_sight: bool,
}

impl Seen {
    fn of(state: &SessionState, task_id: &str, project_id: &str) -> Self {
        let owner = ShellPaneOwner::Task {
            task_id: task_id.to_owned(),
        };
        let is_page_live = state.browser_guest_tasks.contains_key(task_id);
        Self {
            session_id: state
                .session_by_task_id
                .get(task_id)
                .map(|session| session.id.clone()),
            pending_command_label: state.pending_command_label.get(task_id).cloned(),
            is_changes_open: state.changes_open_tasks.contains(task_id),
            is_browser_open: state.browser_open_tasks.contains(task_id),
            is_artifacts_open: state.artifacts_open_tasks.contains(task_id),
            is_shell_open: select_shell_pane_open(state, Some(project_id), &owner),
            is_browser_alive: is_page_live || state.browser_offscreen_tasks.contains(task_id),
            browser_crash: state.browser_crashed_tasks.get(task_id).cloned(),
            is_page_live,
            is_page_driven_out_of_sight: state.browser_offscreen_driven_tasks.contains(task_id),
        }
    }
}

/// What the window alone knows of its panels.
#[derive(Clone, Copy, PartialEq)]
struct ShownPanels {
    description_open: bool,
    workflow_open: bool,
    form_over_artifacts: bool,
    artifacts_motion: Option<ArtifactsViewMotion>,
}

/// `useTaskDisplayKind`, as the window opens.
fn display_kind_now(state: &SessionState, task_id: &str) -> SessionDisplayKind {
    let session = state.session_by_task_id.get(task_id);
    let session_id = session.map(|session| session.id.as_str());
    SessionDisplayKind::from(&get_task_progress(TaskProgressInputs {
        session: session.map(|session| &**session),
        usage: session_id
            .and_then(|id| state.session_usage.get(id))
            .map(|usage| &**usage),
        activity: session_id
            .and_then(|id| state.session_activity.get(id))
            .copied(),
        spawn_progress_label: state.spawn_progress.get(task_id).map(String::as_str),
    }))
}

/// A task, in the project its host names. The windows of the board, of the Agent Monitor and of the Workflows page all
/// draw this one.
#[component]
pub fn TaskDetailWindow(
    task: Shared<Task>,
    window_id: String,
    /// The window in front, which gets the keys.
    is_focused: bool,
    is_maximized: bool,
    /// Opens on the edit form.
    #[props(default)]
    initial_edit: bool,
    title_bar_pointer_down: EventHandler<PointerEvent>,
    /// Starts the fade of the window. It is drawn until that ends.
    request_close: EventHandler<()>,
    /// The project of the task, in a window that is kept while the board shows another one.
    retained_project_id: Option<String>,
    /// Closed, and kept for its browser page.
    #[props(default)]
    parked: bool,
) -> Element {
    let app = use_windows_app();
    let detail = use_task_detail_app();
    let host = use_task_detail_host();
    let links = use_context::<Links>();
    let context = use_window_manager();
    let (manager, layer) = (context.manager, context.layer);
    let is_mac = use_outside().is_mac();
    let screens = use_hook(Screens::here);
    // Hidden, with everything it holds: no terminal, and no way to close it.
    let dormant = parked || retained_project_id.is_some();
    // The task fills a window of the system, and the title bar here is that window's.
    let owns_os_window = layer.owns_os_window;
    let task_id = task.id.clone();
    // The project of the task. The host of a retained window names the one on screen. It is empty and never missing
    // while none is open, as in the original, so the buttons that need a project are there without one.
    let project_id = retained_project_id
        .clone()
        .unwrap_or_else(|| host.project_id.clone());

    let swimlane = host
        .swimlanes
        .iter()
        .find(|lane| lane.id == task.swimlane_id);
    let lane_role = swimlane.and_then(|lane| lane.role.as_ref()?.known());
    let is_isolated = swimlane.is_some_and(|lane| lane.session_target == SessionTarget::Isolated);
    let is_in_todo = lane_role == Some(SwimlaneRole::Todo);
    let is_archived = task.archived_at.is_some();
    let can_show_workflow = task.workflow_id.as_ref().is_some_and(|id| !id.is_empty());

    // A To Do task opens on its form however it is opened, unless an agent runs already. A later move never takes the
    // person out of the form, or into it.
    let opened_on_form = use_hook(|| {
        let kind = display_kind_now(&app.sessions.get(), &task.id);
        initial_edit || (is_in_todo && opens_on_edit_form(kind, lane_role, is_archived))
    });
    let form = use_signal(|| TaskForm::of(&task));
    let mut is_editing = use_signal(|| opened_on_form);
    let mut unsaved = use_signal(UnsavedEdits::default);
    let editing = is_editing();

    let seen = use_store(&app.sessions, {
        let (task_id, project_id) = (task_id.clone(), project_id.clone());
        move |state| Seen::of(state, &task_id, &project_id)
    });
    let skip_delete_confirm = use_store(&app.configs, |configs| configs.config.skip_delete_confirm);
    let is_tiled = use_store(manager.store(), {
        let window_id = window_id.clone();
        move |state| {
            let window = state.window(&window_id);
            window.is_some_and(|window| window.state == WindowState::Tiled)
        }
    });
    let is_browser_popped_out = use_store(&app.pop_outs, {
        let browser = PopOutDescriptor::Browser(PopOutTaskParams {
            project_id: project_id.clone(),
            task_id: task_id.clone(),
        });
        move |pop_outs| pop_outs.is_open(&browser)
    });

    // The panels, and the slide of the Artifacts view.
    let panels = use_hook(|| {
        let page = Rc::new(app.gestures());
        let (sessions, timers) = (detail.sessions.clone(), Rc::clone(&app.timers));
        TaskPanels::new(&task.id, &window_id, is_in_todo, sessions, page, timers)
    });
    let own = use_store(panels.own(), |own| ShownPanels {
        description_open: own.description_open,
        workflow_open: own.workflow_open,
        form_over_artifacts: own.form_over_artifacts,
        artifacts_motion: own.artifacts_motion,
    });
    let mut now = WindowNow {
        project_id: Some(project_id.clone()),
        is_editing: editing,
        is_in_todo,
        is_focused,
        drawer_may_hold_session: false,
    };
    let artifacts_shown = panels.shows_artifacts(&now);
    let drawer_project = artifacts_shown.then_some(project_id.as_str());
    now.drawer_may_hold_session = app
        .views
        .use_drawer_may_hold_task_session(drawer_project, &task_id);
    let terminal_down_under_view = artifacts_shown && now.drawer_may_hold_session;
    use_requests(&task_id, retained_project_id.is_some(), is_editing, &panels);
    use_effect_on(editing, {
        let panels = panels.clone();
        let was_editing = use_hook(|| Rc::new(Cell::new(editing)));
        move |editing| {
            if *editing && !was_editing.replace(*editing) {
                panels.show_form_over_artifacts();
            }
            was_editing.set(*editing);
        }
    });

    // The form took the place of the body once, which ended the page of the Browser pane. So while there is a page, the
    // body stays, out of sight under the form.
    let is_body_concealed = editing && seen.is_page_live;
    let drive = use_agent_drive_veil(seen.session_id.as_deref(), seen.is_page_driven_out_of_sight);

    let attachments = use_attachments(&task_id);
    let branch = Rc::new(use_branch_config(
        &task,
        &form.read().title,
        is_in_todo,
        editing,
    ));
    let session_state = use_task_session_state(TaskSessionInput {
        task: task.clone(),
        is_editing: editing,
        is_archived,
        is_in_todo,
        current_swimlane_role: lane_role,
        dormant,
    });
    let display_kind = SessionDisplayKind::from(&session_state.display_state);
    let surface = task_detail_surface_for(display_kind, lane_role);

    let closing_view = use_hook(|| Rc::new(ClosingView::new(dormant)));
    let close_frozen = use_callback({
        let closing_view = Rc::clone(&closing_view);
        move |()| {
            closing_view.hold();
            request_close.call(());
        }
    });
    let actions = use_task_actions(
        TaskActionsInput {
            task: task.clone(),
            onclose: close_frozen,
            owns_os_window,
            // A window that opened on its form closes on Cancel.
            opened_on_form,
            form,
            is_editing,
            session: session_state.clone(),
            is_archived,
            is_in_todo,
        },
        &branch,
    );
    let live_view = BodyView {
        session_id: session_state
            .session
            .as_ref()
            .map(|session| session.id.clone()),
        display_kind,
        is_suspended: session_state.is_suspended,
        is_toggling: actions.toggling(),
    };
    let body_view = closing_view.show(dormant, live_view.clone());
    // A window that is closed on its form while it has a page is kept. It leaves the form then, or the next open of the
    // task would show the form. Not before, so the window looks the same while it fades.
    use_effect_on(parked, {
        let was_parked = use_hook(|| Rc::new(Cell::new(parked)));
        let (actions, branch) = (actions.clone(), Rc::clone(&branch));
        let has_session = session_state.session.is_some();
        move |parked| {
            if *parked && !was_parked.replace(*parked) && *is_editing.peek() {
                if has_session {
                    actions.cancel(&branch);
                } else {
                    is_editing.set(false);
                }
            }
            was_parked.set(*parked);
        }
    });

    let has_session_context = session_state.has_session_context || actions.toggling();
    let is_session_live = session_state.session.is_some();
    // The states whose body draws the description, so its button always does something.
    let can_show_description = !is_archived
        && task_has_description_content(&task, attachments.saved().len())
        && matches!(
            surface,
            TaskDetailSurface::Terminal | TaskDetailSurface::LaunchOverlay
        );
    // The pane is bound to a session. While one takes the place of another the body draws no pane.
    let can_show_browser =
        host.config.browser_enabled && is_session_live && surface == TaskDetailSurface::Terminal;
    // The shell of a finished task ended with its worktree.
    let can_show_shell = !is_archived && !session_state.is_in_done;
    let can_show_changes = session_state.can_show_changes;

    // What the form holds, asked for when something is about to happen with it.
    let save_blocks = SaveBlocks::of(&form.read(), &branch, &task);
    let has_unsaved_edits = use_callback({
        let (task, branch) = (task.clone(), Rc::clone(&branch));
        move |()| *is_editing.peek() && is_edit_dirty(&form.peek(), &branch, &task)
    });

    let open_in_new_window = use_callback({
        let (detail, project_id) = (detail.clone(), project_id.clone());
        let task = task.clone();
        move |()| {
            drop(open_task_pop_out(
                &detail,
                &task,
                &project_id,
                artifacts_shown,
            ))
        }
    });
    let go = use_callback(move |leaving: Leaving| match leaving {
        Leaving::Close => close_frozen.call(()),
        Leaving::PopOut => open_in_new_window.call(()),
    });
    let leave = use_callback(move |leaving: Leaving| {
        // Asked first, because it reads what the next line writes.
        let has_unsaved_edits = has_unsaved_edits.call(());
        let goes = unsaved.write().leave(leaving, has_unsaved_edits);
        if let Some(leaving) = goes {
            go.call(leaving);
        }
    });
    let close = use_callback(move |()| leave.call(Leaving::Close));
    let pop_out = use_callback(move |()| leave.call(Leaving::PopOut));
    let discard_and_leave = use_callback(move |()| {
        let goes = unsaved.write().discard();
        if let Some(leaving) = goes {
            go.call(leaving);
        }
    });
    let save_and_leave = use_callback({
        let (actions, detail) = (actions.clone(), detail.clone());
        let (task, project_id) = (task.clone(), project_id.clone());
        move |()| {
            let goes = unsaved.write().save(actions.saving());
            let after = match goes {
                None => return,
                // The person asked to close, so it closes although an agent runs.
                Some(Leaving::Close) => AfterSave::Close,
                Some(Leaving::PopOut) => {
                    let (detail, project_id) = (detail.clone(), project_id.clone());
                    let mut saved = Task::clone(&task);
                    saved.title.clone_from(&form.peek().title);
                    AfterSave::Run(Rc::new(move || {
                        drop(open_task_pop_out(
                            &detail,
                            &saved,
                            &project_id,
                            artifacts_shown,
                        ));
                    }))
                }
            };
            drop(actions.save(after));
        }
    });
    let keep_editing = use_callback(move |()| unsaved.write().keep_editing());
    let save = use_callback({
        let actions = actions.clone();
        move |()| drop(actions.save(AfterSave::Stay))
    });
    let save_by_key = use_callback({
        let is_saving = actions.saving();
        move |()| {
            if is_saving || !save_blocks.can_save() {
                return;
            }
            // A click on Save takes the focus away first, and a typed label counts only from then on. A key does not.
            if let Some(field) =
                page::focused().and_then(|field| field.dyn_into::<web_sys::HtmlElement>().ok())
            {
                // Fails for no element of a page.
                let _ = field.blur();
            }
            save.call(());
        }
    });
    let ask_to_delete = use_callback({
        let actions = actions.clone();
        move |()| {
            if skip_delete_confirm {
                drop(actions.delete(false));
            } else {
                actions.set_asks_to_delete(true);
            }
        }
    });

    // A change of the layout by the person: the terminal keeps its picture until its agent has drawn the new size.
    let toggle_maximized = use_callback({
        let (app, manager, window_id) = (app.clone(), manager.clone(), window_id.clone());
        move |()| {
            if owns_os_window {
                drop(app.ask(system_window::Maximize {}));
                return;
            }
            let frame = app
                .gestures()
                .by_test_id(&format!("window-frame-{window_id}"));
            let (manager, window_id) = (manager.clone(), window_id.clone());
            change_layout(frame.as_ref(), move || {
                manager.toggle_maximize_window(&window_id)
            });
        }
    });
    let undock = use_callback({
        let (manager, window_id) = (manager.clone(), window_id.clone());
        move |()| manager.untile_window(&window_id)
    });
    let snap = use_callback({
        let (app, window_id) = (app.clone(), window_id.clone());
        move |direction: SnapDirection| {
            snap_window_by_key(&app.gestures(), &manager, &window_id, direction)
        }
    });

    let toggle = use_callback({
        let (panels, now) = (panels.clone(), now.clone());
        move |panel: TaskPanel| panels.toggle(panel, &now)
    });
    let toggle_browser = use_callback(move |()| toggle.call(TaskPanel::Browser));
    let toggle_changes = use_callback(move |()| toggle.call(TaskPanel::Changes));
    let toggle_shell = use_callback(move |()| toggle.call(TaskPanel::Shell));
    let toggle_description = use_callback(move |()| toggle.call(TaskPanel::Description));
    let toggle_artifacts = use_callback(move |()| toggle.call(TaskPanel::Artifacts));
    let toggle_workflow = use_callback(move |()| toggle.call(TaskPanel::Workflow));
    let close_workflow = use_callback({
        let panels = panels.clone();
        move |()| panels.close_workflow()
    });
    let finish_artifacts_motion = use_callback({
        let (panels, now) = (panels.clone(), now.clone());
        move |()| panels.finish_artifacts_motion(&now)
    });
    // The panel moves the right edge of the terminal.
    use_effect_on(own.workflow_open, {
        let app = app.clone();
        move |_| app.resizes.schedule()
    });

    let link_place = LinkPlace::of(can_show_browser, is_browser_popped_out, dormant);
    let open_link = use_callback({
        let (app, detail) = (app.clone(), detail.clone());
        let (task_id, project_id) = (task_id.clone(), project_id.clone());
        move |url: String| match link_place {
            None => {}
            Some(LinkPlace::PoppedOut) => open_in_pop_out(&app, &links, &project_id, &task_id, url),
            Some(LinkPlace::Here) => {
                if !app.sessions.get().browser_open_tasks.contains(&task_id) {
                    toggle_browser.call(());
                }
                detail.sessions.request_browser_navigate(&task_id, &url);
            }
        }
    });
    use_task_link_browser(&task_id, link_place, open_link);

    let run_shortcut = {
        let (app, task) = (app.clone(), task.clone());
        let project_path = host.project_path.clone();
        move |shortcut: BoardConfigGetShortcutsResultItem| {
            let cwd = task.worktree_path.as_ref().unwrap_or(&project_path).clone();
            let command = resolve_shortcut_command(
                &shortcut.command,
                &ShortcutContext {
                    cwd: cwd.clone(),
                    branch_name: task.branch_name.clone().unwrap_or_default(),
                    task_title: task.title.clone(),
                    project_path: project_path.clone(),
                },
            );
            drop(app.ask(shell::Exec { command, cwd }));
        }
    };

    // An agent that starts puts the form away, and saves what is in it.
    use_effect_on(has_session_context, {
        let had_session_context = use_hook(|| Rc::new(Cell::new(has_session_context)));
        let (host, task) = (host.clone(), task.clone());
        move |has_session_context| {
            let had = had_session_context.replace(*has_session_context);
            if had || !has_session_context || !*is_editing.peek() {
                return;
            }
            if let Some(update) = auto_save(&form.peek(), &task) {
                drop(host.actions.update_task(update));
                is_editing.set(false);
            }
        }
    });

    let step_column = use_callback({
        let (app, host, actions) = (app.clone(), host.clone(), actions.clone());
        let swimlane_id = task.swimlane_id.clone();
        let is_stepping = use_hook(|| Rc::new(Cell::new(false)));
        move |direction: ColumnStepDirection| {
            // A second press while a step is on its way is dropped, and so is one at the edge of the board.
            if is_stepping.get() {
                return;
            }
            let Some(target) = adjacent_swimlane(&host.swimlanes, &swimlane_id, direction) else {
                return;
            };
            is_stepping.set(true);
            let moving = actions.move_to(&target.id, true);
            let is_stepping = Rc::clone(&is_stepping);
            let step = async move {
                moving.await;
                is_stepping.set(false);
            };
            app.host.spawn(step.boxed_local());
        }
    });

    let title_bar = use_element_ref();
    let owns_keys = is_focused && !host.shortcuts_suppressed;
    let asks = unsaved.read().asks();
    let is_asking = asks.is_some()
        || actions.asks_to_delete()
        || actions.asks_to_send_to_backlog()
        || actions.asks_to_enable_worktree();
    use_task_window_keys(
        TakenKeys {
            any: owns_keys,
            save: editing && !artifacts_shown && !is_asking && !attachments.is_preview_open(),
            browser: can_show_browser && !editing,
            changes: can_show_changes && !editing,
            shell: can_show_shell && !editing,
            description: can_show_description && !editing,
            column_step: !editing && !is_archived,
            snap: !owns_os_window,
        },
        &KeyActions {
            toggle_maximized,
            close,
            save: save_by_key,
            toggle_browser,
            toggle_artifacts,
            toggle_changes,
            toggle_shell,
            toggle_description,
            step_column,
            snap,
        },
        &title_bar,
    );
    // Escape never closes the Artifacts view, nor the window under it: there it takes back one thing, such as a mark, the
    // lit tool or a live board. The frame of a window of the system has an Escape of its own.
    let close_by_escape = use_callback(move |()| {
        if !artifacts_shown {
            close.call(());
        }
    });
    use_escape(owns_keys && !owns_os_window, close_by_escape);
    // A click beside the window closes it in the same way. No click reaches a window out of sight, whose page would end.
    use_effect_on((dormant, window_id.clone()), {
        let closers = app.layers.closers.clone();
        let screens = screens.clone();
        move |(dormant, window_id)| {
            (!dormant).then(|| {
                closers.register(window_id, move || {
                    let _screens = screens.enter();
                    close.call(());
                });
                let window_id = window_id.clone();
                Subscription::new(move || closers.unregister(&window_id))
            })
        }
    });
    // The button took the focus, or a key did it. The terminal gets the next one.
    use_effect_on(is_maximized, {
        let was_maximized = use_hook(|| Rc::new(Cell::new(is_maximized)));
        let window_id = window_id.clone();
        move |is_maximized| {
            if was_maximized.replace(*is_maximized) == *is_maximized {
                return;
            }
            let terminal =
                format!("[data-testid=\"window-frame-{window_id}\"] .xterm-helper-textarea");
            let found =
                page::document().and_then(|page| page.query_selector(&terminal).ok().flatten());
            if let Some(terminal) = found {
                page::focus(&terminal);
            }
        }
    });

    let body_slot = use_element_ref();
    queue_effect({
        let (app, panels, now) = (app.clone(), panels.clone(), now);
        let (closing_view, body_slot) = (Rc::clone(&closing_view), body_slot.clone());
        move || {
            closing_view.keep(live_view);
            panels.watch_artifacts_motion(&now);
            // The person put the view away, so the terminal under it gets the keys, unless they went on to something
            // else meanwhile.
            if panels.take_terminal_focus(&now)
                && !focus_is_in_typing_surface(&BrowserPage)
                && !app.overlays.is_any_overlay_open()
            {
                focus_quietly(body_slot.get(), AGENT_TERMINAL_INPUT);
            }
        }
    });

    let press_title_bar = {
        let title_bar = title_bar.clone();
        move |event: PointerEvent| {
            // The middle button closes, by its shortcut.
            let is_main =
                event.trigger_button() == Some(dioxus::html::input_data::MouseButton::Primary);
            if !owns_os_window && is_main && !is_interactive(event.web(), &title_bar) {
                title_bar_pointer_down.call(event);
            }
        }
    };
    let double_click_title_bar = {
        let title_bar = title_bar.clone();
        move |event: MouseEvent| {
            if !owns_os_window && !is_interactive(event.web(), &title_bar) {
                toggle_maximized.call(());
            }
        }
    };

    // One button for both title bars. A window of the system has nowhere to go.
    let pop_out_button = (!owns_os_window).then(|| {
        rsx! {
            PopOutButton {
                descriptor: PopOutDescriptor::TaskDetail(PopOutTaskDetailParams {
                    task_id: task.id.clone(),
                    project_id: project_id.clone(),
                    artifacts_view: None,
                    artifact_id: None,
                    version: None,
                    place: None,
                    task_display_id: task.display_id,
                    task_title: task.title.clone(),
                }),
                subtle: true,
                on_open: pop_out,
            }
        }
    });
    let copy_id = use_copy_display_id(task.display_id);
    let act = |run: fn(&TaskActions)| {
        let actions = actions.clone();
        move |()| run(&actions)
    };
    let form_covers_artifacts = own.form_over_artifacts && (editing || is_in_todo);
    let title_bar_content = if editing {
        rsx! {
            EditTitleBar {
                task: task.clone(),
                artifacts_project_id: project_id.clone(),
                artifacts_shown,
                ontoggleartifacts: toggle_artifacts,
                workflow_open: can_show_workflow.then_some(own.workflow_open),
                ontoggleworkflow: toggle_workflow,
                is_maximized,
                ontogglemaximized: toggle_maximized,
                onclose: close,
                pop_out_button,
                owns_os_window,
                copied: copy_id.copied,
                oncopy: copy_id.copy,
            }
        }
    } else {
        let select_command = {
            let actions = actions.clone();
            move |command| drop(actions.select_command(&command))
        };
        let move_to = {
            let actions = actions.clone();
            move |swimlane_id: String| drop(actions.move_to(&swimlane_id, false))
        };
        let close_browser = {
            let (host, task_id, project_id) =
                (Rc::clone(&app.host), task_id.clone(), project_id.clone());
            move |()| host.close_browser_for_task(&task_id, &project_id)
        };
        rsx! {
            TaskDetailHeader {
                task: task.clone(),
                onclose: close,
                onedit: move |()| is_editing.set(true),
                window_showing: !dormant,
                is_in_front: is_focused && !dormant,
                can_toggle: session_state.can_toggle,
                is_session_active: session_state.is_session_active,
                is_queued: session_state.is_queued,
                is_thinking: session_state.is_thinking,
                is_idle: session_state.is_idle,
                turn_ended: session_state.turn_ended,
                is_archived,
                is_isolated,
                toggling: actions.toggling(),
                ontoggle: act(|actions| drop(actions.toggle())),
                oncommand: select_command,
                onarchive: act(|actions| drop(actions.archive())),
                onsendtobacklog: act(|actions| drop(actions.send_to_backlog())),
                ondelete: ask_to_delete,
                onmoveto: move_to,
                move_targets: move_targets(&host, &task),
                shortcuts: app.views.runnable_shortcuts(&host.shortcuts),
                onshortcut: run_shortcut,
                project_path: Some(host.project_path.clone()),
                can_show_changes,
                changes_open: seen.is_changes_open,
                ontogglechanges: toggle_changes,
                can_show_shell,
                shell_open: seen.is_shell_open,
                ontoggleshell: toggle_shell,
                can_show_browser,
                browser_open: seen.is_browser_open,
                ontogglebrowser: toggle_browser,
                artifacts_open: seen.is_artifacts_open && !form_covers_artifacts,
                ontoggleartifacts: toggle_artifacts,
                artifacts_project_id: project_id.clone(),
                browser_alive: seen.is_browser_alive,
                browser_crash: seen.browser_crash,
                browser_driving: drive.visible,
                onclosebrowser: close_browser,
                can_show_description,
                description_open: own.description_open,
                ontoggledescription: toggle_description,
                can_show_workflow,
                workflow_open: own.workflow_open,
                ontoggleworkflow: toggle_workflow,
                is_maximized,
                ontogglemaximized: toggle_maximized,
                onundock: is_tiled.then_some(undock),
                pop_out_button,
                owns_os_window,
            }
        }
    };

    let (suspended_by, start_blocked_reason) = match &session_state.display_state {
        SessionDisplayState::Suspended {
            suspended_by,
            start_blocked_reason,
            ..
        } => (suspended_by.clone(), start_blocked_reason.clone()),
        _ => (None, None),
    };
    let preview = {
        let attachments = attachments.clone();
        move |attachment: AttachmentWithPreview| attachments.open_preview(&attachment)
    };
    let open_external = {
        let attachments = attachments.clone();
        move |attachment: AttachmentWithPreview| drop(attachments.open_external(&attachment))
    };
    let cancel = {
        let (actions, branch) = (actions.clone(), Rc::clone(&branch));
        move |()| actions.cancel(&branch)
    };
    let resume_error = actions.resume_error();
    let artifacts_view = (artifacts_shown && !project_id.is_empty()).then(|| {
        app.views.artifacts_view(ArtifactsViewInput {
            task: task.clone(),
            project_id: project_id.clone(),
            showing: !dormant,
            owns_keys,
            on_show_agent: toggle_artifacts,
            on_close_window: owns_os_window.then_some(close),
            motion: own.artifacts_motion,
            on_motion_end: finish_artifacts_motion,
        })
    });
    let workflow_panel = (own.workflow_open && can_show_workflow && !dormant).then(|| {
        app.views.task_workflow_panel(TaskWorkflowPanelInput {
            task: task.clone(),
            task_project_id: Some(project_id.clone()),
            onclose: close_workflow,
        })
    });
    let delete_button = is_in_todo.then(|| {
        rsx! {
            button {
                r#type: "button",
                onclick: move |_| ask_to_delete.call(()),
                class: "flex items-center gap-1.5 rounded px-3 py-1.5 text-xs text-fg-faint transition-colors hover:bg-danger/10 hover:text-danger",
                Icon { icon: TRASH_2, size: 14.0 }
                {t!("Delete")}
            }
        }
    });
    let is_body_inert = is_body_concealed || artifacts_shown;
    let title_bar_class = if owns_os_window {
        os_title_bar_class(is_mac)
    } else {
        ""
    };
    rsx! {
        div {
            class: "flex h-full w-full flex-col overflow-hidden",
            "data-testid": "task-detail-dialog",
            "data-detail-task-id": "{task_id}",
            div {
                onmounted: move |event| title_bar.keep(&event),
                class: "border-b border-edge flex-shrink-0 select-none {title_bar_class}",
                "data-testid": "task-detail-titlebar",
                onpointerdown: press_title_bar,
                ondoubleclick: double_click_title_bar,
                {title_bar_content}
            }
            div { class: "flex-1 min-h-0 flex overflow-hidden",
                div {
                    class: if is_body_inert {
                        "flex-1 min-w-0 min-h-0 flex flex-col overflow-hidden relative"
                    } else {
                        "flex-1 min-w-0 min-h-0 flex flex-col overflow-hidden"
                    },
                    // The body has this one place, with the form and without. A page of the Browser pane ends when
                    // anything above it is made again, and stops drawing with `visibility: hidden` or no size.
                    if !editing || is_body_concealed {
                        div {
                            onmounted: move |event| body_slot.keep(&event),
                            class: if is_body_concealed {
                                "absolute inset-0 flex flex-col opacity-0 pointer-events-none"
                            } else {
                                "contents"
                            },
                            "aria-hidden": is_body_inert.then_some("true"),
                            "inert": is_body_inert.then_some(INERT),
                            "data-testid": "task-detail-body-slot",
                            TaskDetailBody {
                                task: task.clone(),
                                is_focused: is_focused && !is_body_concealed,
                                is_archived,
                                is_in_todo,
                                is_in_done: session_state.is_in_done,
                                lane_role,
                                has_session_context,
                                session_id: body_view.session_id,
                                display_kind: body_view.display_kind,
                                is_suspended: body_view.is_suspended,
                                suspended_by,
                                start_blocked_reason,
                                toggling: body_view.is_toggling,
                                pending_action: actions.pending_action(),
                                pending_command_label: seen.pending_command_label,
                                saved_attachments: attachments.saved().to_vec(),
                                onpreview: preview,
                                onopenexternal: open_external,
                                ontoggle: act(|actions| drop(actions.toggle())),
                                changes_open: seen.is_changes_open,
                                project_path: host.project_path.clone(),
                                resume_failed: resume_error.is_some(),
                                resume_error,
                                onresetsession: act(|actions| drop(actions.reset_session())),
                                browser_open: seen.is_browser_open,
                                description_peek_open: own.description_open,
                                retained_project_id,
                                // Under the Artifacts view the terminal stays, so it is there when the view goes.
                                dormant: dormant || is_body_concealed || terminal_down_under_view,
                                parked,
                                concealed: is_body_concealed,
                                link_browser: link_place.map(|_| open_link),
                            }
                        }
                    }
                    if editing {
                        div {
                            class: "px-4 py-4 flex-1 flex flex-col min-h-0 overflow-y-auto",
                            "data-testid": "task-detail-edit-scroll",
                            "inert": artifacts_shown.then_some(INERT),
                            TaskDetailEditForm {
                                task: task.clone(),
                                form,
                                attachments: attachments.clone(),
                                branch_config: Rc::clone(&branch),
                                is_session_active: session_state.is_session_active,
                                is_archived,
                                is_in_todo,
                            }
                        }
                        div {
                            class: "px-4 py-3 border-t border-edge flex-shrink-0",
                            "inert": artifacts_shown.then_some(INERT),
                            DialogFooterActions {
                                oncancel: cancel,
                                onsubmit: save,
                                submit_label: t!("Save"),
                                busy: actions.saving(),
                                disabled: !save_blocks.can_save(),
                                disabled_reason: (save_blocks.description_overage > 0)
                                    .then(|| t!("The description is too long to start an agent with.")),
                                leading: delete_button,
                            }
                        }
                    }
                    {artifacts_view}
                }
                {workflow_panel}
            }
        }
        {
            questions(
                &task.title,
                &actions,
                &detail.configs,
                (
                    asks,
                    save_blocks.can_save(),
                    UnsavedAnswers {
                        save: save_and_leave,
                        discard: discard_and_leave,
                        keep_editing,
                    },
                ),
                &attachments,
            )
        }
    }
}

/// The columns that the menu offers. A finished task goes back to any but Done, on the board it finished on.
fn move_targets(host: &TaskDetailHost, task: &Task) -> MoveTargets {
    let is_archived = task.archived_at.is_some();
    let lanes = if is_archived {
        lanes_on_same_board(&host.swimlanes, &task.swimlane_id)
    } else {
        host.swimlanes.clone()
    };
    let board_id = board_id_of_lane(&lanes, &task.swimlane_id);
    move_targets_of(&lanes, &host.boards, board_id, |lane| {
        lane.id != task.swimlane_id
            && !lane.is_ghost
            && !(is_archived && lane.role == Some(SwimlaneRole::Done.into()))
    })
}

/// Hears a request to edit the task, or to show its artifacts, while the window is there already. The one that opened
/// the window counts no more.
///
/// A window kept for another project takes none: the Agent Monitor asked, for its own window of the task.
fn use_requests(task_id: &str, is_retained: bool, is_editing: Signal<bool>, panels: &TaskPanels) {
    let detail = use_task_detail_app();
    let screens = use_hook(Screens::here);
    let ignores = use_hook(|| Rc::new(Cell::new(false)));
    ignores.set(is_retained);
    use_effect_on(task_id.to_owned(), {
        let panels = panels.clone();
        move |task_id| {
            let (replica, task_id) = (detail.replica.clone(), task_id.clone());
            // Taken, so a later open of the task that asks for no view finds none.
            replica.take_artifacts_view_request(&task_id);
            let state = detail.sessions.get();
            let seen = Cell::new((
                state.task_edit_request.clone(),
                state.artifacts_view_request.clone(),
            ));
            detail.sessions.store().subscribe(move |state, _| {
                let asked = (
                    state.task_edit_request.clone(),
                    state.artifacts_view_request.clone(),
                );
                let (edit, view) = seen.replace(asked.clone());
                if ignores.get() {
                    return;
                }
                let _screens = screens.enter();
                // Compared by what they are and not by what they say: a second request for the task counts too.
                let names_task = |request: &Option<Shared<TaskRequest>>| {
                    request
                        .as_ref()
                        .is_some_and(|request| request.task_id == task_id)
                };
                if asked.0 != edit && names_task(&asked.0) {
                    let mut is_editing = is_editing;
                    is_editing.set(true);
                    // The form may be up already, under the Artifacts view.
                    panels.show_form_over_artifacts();
                }
                if asked.1 != view && names_task(&asked.1) {
                    panels.show_artifacts_over_form();
                    replica.take_artifacts_view_request(&task_id);
                }
            })
        }
    });
}

/// Focuses an element in `within` without moving what is scrolled.
fn focus_quietly(within: Option<web_sys::Element>, selector: &str) {
    let found = within.and_then(|within| within.query_selector(selector).ok().flatten());
    if let Some(field) = found.and_then(|field| field.dyn_into::<web_sys::HtmlElement>().ok()) {
        let options = web_sys::FocusOptions::new();
        options.set_prevent_scroll(true);
        // Fails for no element of a page.
        let _ = field.focus_with_options(&options);
    }
}
