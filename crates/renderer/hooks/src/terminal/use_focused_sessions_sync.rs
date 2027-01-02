//! Decides which terminals get their output, which ones draw with WebGL, and which ones wait out of sight.
//!
//! The main process sends the output of a session only to a window that asked for it. So every terminal the person
//! can see has to be in the list this sends, and one that nobody sees should not be.

use std::cell::RefCell;
use std::rc::Rc;

use crate::terminal::terminal_visibility::{
    TerminalLayer, TerminalVisibilityInput, TerminalVisibilityPlan, TerminalVisibilityWindow,
    plan_terminal_visibility,
};
use dioxus::core::{queue_effect, use_hook};
use dioxus::prelude::use_context;
use indexmap::IndexSet;
use kangentic_shared_types::{
    SerializedWorkspaceWindowKind as WindowKind, SerializedWorkspaceWindowState as WindowState,
    ShellPaneOwner,
};
use kangentic_ui_stores::config::ConfigState;
use kangentic_ui_stores::projects::ProjectsState;
use kangentic_ui_stores::sessions::SessionState;
use kangentic_ui_stores::workflows::WorkflowsState;
use kangentic_ui_stores::workflows_page::WorkflowsPageState;
use kangentic_ui_stores::{Shared, Store, Subscription};
use kangentic_ui_stores_board::board::{BoardState, BoardView};
use kangentic_ui_stores_board::sessions::{
    find_session_for_task, mounted_shell_pane_ids, select_current_project_transient_session_ids,
    transient_key,
};
use kangentic_ui_utils_board::Registration;
use kangentic_ui_utils_board::terminal::focused_sessions::{
    FocusedSessionsInput, derive_focused_session_ids,
};
use kangentic_ui_utils_board::terminal::focused_terminals::FocusedTerminals;
use kangentic_ui_utils_text::terminal::parked_terminals::ParkedTerminals;
use kangentic_ui_utils_text::terminal::terminal_webgl::{WEBGL_ATTACH_BUDGET, WebglAttachments};

use crate::reactive::{Effect, use_followed};
use crate::terminal::use_terminal_resize::panel_session_id;

/// A window of the board or of the Command Terminal, as far as its terminal goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalWindow {
    pub id: String,
    /// The task, the slot or the session it is for.
    pub anchor: String,
    /// The session it was opened with. A task can have another one by now.
    pub session_id: Option<String>,
    pub kind: WindowKind,
    pub state: WindowState,
    pub z_index: i32,
}

pub trait FocusedSessionsWindow {
    /// The windows of `boardWindowManager`, in the order of `order`: the last one was used last.
    fn board_windows(&self) -> Vec<TerminalWindow>;
    /// The same for `commandWindowManager`.
    fn command_windows(&self) -> Vec<TerminalWindow>;
    /// Calls `changed` after each change of either, until what comes back is dropped.
    fn on_windows_changed(&self, changed: Rc<dyn Fn()>) -> Subscription;
    /// `sessions.setFocused`, whose answer nobody reads.
    fn set_focused(&self, session_ids: Vec<String>);
}

/// The stores this reads, and the terminals it tells. The root makes one and gives it as a context.
#[derive(Clone)]
pub struct FocusedSessionsPage {
    pub window: Rc<dyn FocusedSessionsWindow>,
    pub board: Store<BoardState>,
    pub config: Store<ConfigState>,
    pub projects: Store<ProjectsState>,
    pub sessions: Store<SessionState>,
    pub workflows: Store<WorkflowsState>,
    pub workflows_page: Store<WorkflowsPageState>,
    pub webgl: WebglAttachments,
    pub parked: Rc<ParkedTerminals>,
    pub focused: Rc<FocusedTerminals>,
}

/// A window of the board. It is the same one as long as the parts the original compares are the same.
#[derive(Debug, Clone)]
struct BoardWindow(TerminalWindow);

impl PartialEq for BoardWindow {
    fn eq(&self, other: &Self) -> bool {
        fn key(BoardWindow(window): &BoardWindow) -> (&str, &str, WindowKind, WindowState, i32) {
            let session_id = window.session_id.as_deref().unwrap_or_default();
            (
                &window.id,
                session_id,
                window.kind,
                window.state,
                window.z_index,
            )
        }
        key(self) == key(other)
    }
}

/// The same for a window of the Command Terminal, whose session comes from its slot.
#[derive(Debug, Clone)]
struct CommandWindow(TerminalWindow);

impl PartialEq for CommandWindow {
    fn eq(&self, other: &Self) -> bool {
        fn key(CommandWindow(window): &CommandWindow) -> (&str, &str, WindowState, i32) {
            (&window.id, &window.anchor, window.state, window.z_index)
        }
        key(self) == key(other)
    }
}

/// What is on screen. The lists are sent again when any of it is another value.
#[derive(Debug, Clone, PartialEq)]
pub struct TerminalsOnScreen {
    view: BoardView,
    is_panel_in_settings: bool,
    panel_session_id: Option<String>,
    dialog_session_ids: Shared<Vec<String>>,
    remote_detail_task_ids: Shared<Vec<String>>,
    is_command_bar_visible: bool,
    transient_session_ids: Vec<String>,
    workflow_agent_session_id: Option<String>,
    shell_pane_session_ids: Vec<String>,
    board_windows: Vec<BoardWindow>,
    command_windows: Vec<CommandWindow>,
    project_id: Option<String>,
}

impl TerminalsOnScreen {
    /// `panel_shows_terminal` is whether the bottom panel has its terminal in the page now. A closed one has none.
    #[must_use]
    pub fn read(page: &FocusedSessionsPage, panel_shows_terminal: bool) -> Self {
        let sessions = page.sessions.get();
        let project_id = page.projects.get().current_id().map(str::to_owned);
        let project = project_id.as_deref();
        let is_workflows_page_open = page.workflows_page.get().page_open;
        let agent_pane = page.workflows.get().agent_pane_session_id.clone();
        let board = page.board.get();
        let other_boards = board.other_board_task_ids();
        Self {
            view: board.active_view,
            is_panel_in_settings: page.config.get().config.terminal_panel_visible,
            panel_session_id: panel_session_id(
                &sessions,
                &other_boards,
                project,
                panel_shows_terminal,
            ),
            dialog_session_ids: Shared::clone(&sessions.dialog_session_ids),
            remote_detail_task_ids: Shared::clone(&sessions.remote_detail_task_ids),
            is_command_bar_visible: sessions.command_bar_visible,
            transient_session_ids: select_current_project_transient_session_ids(
                &sessions.transient_sessions,
                project,
            ),
            workflow_agent_session_id: agent_pane.filter(|_| is_workflows_page_open),
            shell_pane_session_ids: mounted_shell_pane_ids(&sessions),
            board_windows: page
                .window
                .board_windows()
                .into_iter()
                .map(BoardWindow)
                .collect(),
            command_windows: page
                .window
                .command_windows()
                .into_iter()
                .map(CommandWindow)
                .collect(),
            project_id,
        }
    }

    fn windows(&self, sessions: &SessionState) -> Vec<TerminalVisibilityWindow> {
        let window =
            |order: usize, window: &TerminalWindow, layer, session_id| TerminalVisibilityWindow {
                window_id: window.id.clone(),
                session_id,
                has_terminal: window.kind != WindowKind::Conversation,
                is_maximized: window.state == WindowState::Maximized,
                z_index: window.z_index,
                order_index: i32::try_from(order).unwrap_or(i32::MAX),
                layer,
            };
        // A task's window keeps the session it was opened with. The terminal goes by the one that runs now.
        let of_task = |task_id: &str| {
            let session = find_session_for_task(&sessions.sessions, task_id);
            session.map(|session| session.id.clone())
        };
        let board = self
            .board_windows
            .iter()
            .enumerate()
            .map(|(order, BoardWindow(managed))| {
                let session_id = match managed.kind {
                    WindowKind::TaskDetail => of_task(&managed.anchor),
                    _ => managed.session_id.clone(),
                };
                window(order, managed, TerminalLayer::Board, session_id)
            });
        // A panel that is closed has no terminals in the page.
        let command = self
            .project_id
            .iter()
            .filter(|_| self.is_command_bar_visible);
        let command = command.flat_map(|project_id| {
            self.command_windows
                .iter()
                .enumerate()
                .map(move |(order, CommandWindow(managed))| {
                    let key = transient_key(project_id, &managed.anchor);
                    let entry = sessions.transient_sessions.get(&key);
                    let session_id = entry.map(|entry| entry.session_id.clone());
                    window(order, managed, TerminalLayer::Command, session_id)
                })
        });
        board.chain(command).collect()
    }
}

/// Tells the terminals and the main process what is on screen.
pub struct FocusedSessions {
    page: FocusedSessionsPage,
    sent: Effect<TerminalsOnScreen>,
    last_plan: Rc<RefCell<Option<TerminalVisibilityPlan>>>,
    /// A terminal that comes after the plan was made gets what the plan says of it.
    _attachments: Registration,
}

fn apply_webgl_plan(webgl: &WebglAttachments, plan: &TerminalVisibilityPlan) {
    webgl.apply_plan(
        plan.webgl_attach_session_ids.iter().map(String::as_str),
        plan.webgl_suspend_session_ids.iter().map(String::as_str),
    );
}

impl FocusedSessions {
    #[must_use]
    pub fn new(page: FocusedSessionsPage) -> Self {
        let last_plan = Rc::<RefCell<Option<TerminalVisibilityPlan>>>::default();
        let (webgl, known) = (page.webgl.clone(), Rc::clone(&last_plan));
        let attachments = page.webgl.on_changed(move || {
            let plan = known.borrow().clone();
            if let Some(plan) = plan {
                apply_webgl_plan(&webgl, &plan);
            }
        });
        Self {
            page,
            sent: Effect::default(),
            last_plan,
            _attachments: attachments,
        }
    }

    /// Sends the lists, when something on screen is not what it was.
    ///
    /// Nothing is sent when the layout goes away. It goes only with the whole page, and whoever ends that tells
    /// the main process.
    pub fn after_draw(&self, screen: TerminalsOnScreen) {
        self.sent.update(screen, |screen| {
            self.send(screen);
            None
        });
    }

    fn send(&self, screen: &TerminalsOnScreen) {
        let page = &self.page;
        let sessions = page.sessions.get();
        let is_backlog = screen.view == BoardView::Backlog;
        let plan = plan_terminal_visibility(&TerminalVisibilityInput {
            board_layer_parked: is_backlog,
            windows: screen.windows(&sessions),
            panel_session_id: screen.panel_session_id.clone(),
            webgl_budget: WEBGL_ATTACH_BUDGET.saturating_sub(page.webgl.reservation_count()),
        });
        let mut parked: IndexSet<String> = plan.parked_session_ids.iter().cloned().collect();
        if is_backlog {
            // A task's shell is in the task's window, which the backlog hides. One of a Command Terminal is not.
            let is_of_task = |id: &&String| {
                let mut all = sessions.sessions.iter();
                let owner = all
                    .find(|session| session.id == **id)
                    .and_then(|session| session.shell_for.as_ref()?.as_ref());
                matches!(owner, Some(ShellPaneOwner::Task { .. }))
            };
            parked.extend(
                screen
                    .shell_pane_session_ids
                    .iter()
                    .filter(is_of_task)
                    .cloned(),
            );
        }

        // The order counts. A terminal that comes back into view measures itself at once, and a character of the
        // plain renderer is wider than one of WebGL. So the renderer comes first.
        self.last_plan.replace(Some(plan.clone()));
        apply_webgl_plan(&page.webgl, &plan);
        // Then it asks for what it missed, before the main process sends anything new.
        page.parked.sync(parked.clone());

        let is_shown_elsewhere = |task_id: &String| screen.remote_detail_task_ids.contains(task_id);
        let remotely_owned: IndexSet<String> = sessions
            .sessions
            .iter()
            .filter(|session| is_shown_elsewhere(&session.task_id))
            .map(|session| session.id.clone())
            .collect();
        let focused = derive_focused_session_ids(&FocusedSessionsInput {
            is_board_view: screen.view == BoardView::Board,
            terminal_panel_visible: Some(screen.is_panel_in_settings),
            panel_session_id: screen.panel_session_id.as_deref(),
            dialog_session_ids: &screen.dialog_session_ids,
            command_bar_visible: screen.is_command_bar_visible,
            transient_session_ids: &screen.transient_session_ids,
            parked_session_ids: Some(&parked),
            remotely_owned_session_ids: Some(&remotely_owned),
            workflow_agent_session_id: screen.workflow_agent_session_id.as_deref(),
            shell_pane_session_ids: &screen.shell_pane_session_ids,
        });
        page.focused.sync(&focused);
        page.window.set_focused(focused.into_iter().collect());
    }
}

/// `useFocusedSessionsSync`. One component calls it, the layout around every page, because a panel can show a
/// terminal over any of them.
pub fn use_focused_sessions_sync(panel_shows_terminal: bool) {
    let page = use_context::<FocusedSessionsPage>();
    let reads = page.clone();
    let follows = page.clone();
    let screen = use_followed(
        move |changed| {
            fn each<S: kangentic_ui_stores::State>(
                store: &Store<S>,
                changed: &Rc<dyn Fn()>,
            ) -> Subscription {
                let changed = Rc::clone(changed);
                store.subscribe(move |_, _| changed())
            }
            vec![
                each(&follows.board, &changed),
                each(&follows.config, &changed),
                each(&follows.projects, &changed),
                each(&follows.sessions, &changed),
                each(&follows.workflows, &changed),
                each(&follows.workflows_page, &changed),
                follows.window.on_windows_changed(changed),
            ]
        },
        move || TerminalsOnScreen::read(&reads, panel_shows_terminal),
    );
    let focused = use_hook(|| Rc::new(FocusedSessions::new(page)));
    queue_effect(move || focused.after_draw(screen));
}
