//! The window as the hooks and dialogs see it: each question goes to the core, and the rest to the stores and the
//! window layers that are there. No decision is made in it.

use std::rc::Rc;

use futures_util::FutureExt as _;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_core_link::Request;
use kangentic_error_reporting::handled_error_copy::{CaughtError, HandledErrorContexts};
use kangentic_shared_types::*;
use kangentic_ui_app::browser_page::{BrowserElement, BrowserPage};
use kangentic_ui_app::terminal_page::PageClipboard;
use kangentic_ui_app::{AppStores, Frame};
use kangentic_ui_command_bar::command_terminal_page::CommandTerminalPage;
use kangentic_ui_command_bar::layer::command_terminal_layer::reconcile_command_terminal_windows;
use kangentic_ui_command_bar::panel::reopen_panel::clear_panel_enter_skip;
use kangentic_ui_hooks::git::use_base_ref_kind::BaseRefWindow;
use kangentic_ui_hooks::git::use_git_work_state::GitWorkWindow;
use kangentic_ui_hooks::input::use_command_bar::{CommandBarWindow, OpenPanel};
use kangentic_ui_hooks::input::use_cycle_shortcuts::{CycleHost, CycleWindow};
use kangentic_ui_hooks::ipc_error::ipc_failure_toast_fields;
use kangentic_ui_hooks::projects::use_add_project::AddProjectWindow;
use kangentic_ui_hooks::terminal::use_focused_sessions_sync::{
    FocusedSessionsWindow, TerminalWindow,
};
use kangentic_ui_hooks::terminal::use_mobile_terminal_streams_sync::MobileStreamsWindow;
use kangentic_ui_hooks::terminal::use_terminal_resize::TerminalPanelWindow;
use kangentic_ui_hooks::window::{HooksWindow, WindowFocus};
use kangentic_ui_settings_panel::app::SettingsWindow;
use kangentic_ui_settings_panel::settings::accounts::login_terminal::{
    HearLoginOutput, LoginWindow,
};
use kangentic_ui_sidebar::sidebar::project_sidebar::sidebar_project_order::{
    group_sidebar_projects, sidebar_visual_order,
};
use kangentic_ui_stores::projects::OpenProjectOutcome;
use kangentic_ui_stores::sessions::DetailOptions;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores_board::board::BoardView;
use kangentic_ui_stores_board::sessions::{CommandTerminalPromptLaunch, find_session_for_task};
use kangentic_ui_stores_board::window::{Answer, FailureText, OpenProject, Toast, Window};
use kangentic_ui_stores_board::{Shared, Subscription};
use kangentic_ui_utils_board::board::board_prompt_start::{
    start_board_prompt_in_background, toast_no_terminal_for_board_prompt,
};
use kangentic_ui_utils_board::dictation::dictation_target::{
    FocusedWindow, TerminalView, TerminalWindowLayer, TerminalWindowLayers, WindowContent,
    resolve_focused_window_terminal,
};
use kangentic_ui_utils_board::git_branches::{BranchSource, BranchesAnswer};
use kangentic_ui_utils_board::open::TransientSessionEntry;
use kangentic_ui_utils_board::page::Spawn;
use kangentic_ui_utils_board::terminal::terminal_arrival_focus::{ArrivalFocus, ArrivalFocusSite};
use kangentic_ui_utils_text::projects::project_probe::ProjectPaths;
use kangentic_ui_utils_text::terminal::terminal_clipboard::Clipboard;
use kangentic_ui_window_manager::terminal::browser::PageElement;
use kangentic_ui_window_manager::{ManagedWindow, WindowManager, WindowsApp};
use kangentic_window_api::local_fonts::LocalFontList;
use kangentic_window_api::messages::{
    accounts, analytics, board_config, config, dialog, git, keybindings, mobile, pop_out, projects,
    sessions, shell,
};
use kangentic_window_api::web_fonts::WebFonts;
use web_sys::HtmlElement;

/// See the head of this file. There is one for the whole page.
pub struct PageAround {
    pub stores: AppStores,
    pub windows: WindowsApp,
    pub frame: Frame,
    pub arrival: Rc<ArrivalFocus>,
    /// `platform` of the original.
    pub platform: &'static str,
    pub command: CommandTerminalPage,
    /// The fonts of this computer that a terminal can use.
    pub fonts: LocalFontList<WebFonts>,
}

fn owned(text: Option<&str>) -> Option<String> {
    text.map(str::to_owned)
}

/// The window of a layer that has the focus.
struct Focused {
    is_mounted: bool,
    id: Option<String>,
    window: Option<Shared<ManagedWindow>>,
    /// Without the project that some layers put in front.
    task_id: String,
}

impl Focused {
    fn layer(&self) -> TerminalWindowLayer<'_> {
        TerminalWindowLayer {
            is_mounted: self.is_mounted,
            focused_window_id: self.id.as_deref(),
            focused_window: self.window.as_ref().map(|window| FocusedWindow {
                content: match window.kind {
                    SerializedWorkspaceWindowKind::Conversation => WindowContent::Conversation,
                    SerializedWorkspaceWindowKind::CommandTerminal => {
                        WindowContent::CommandTerminal {
                            slot: &window.anchor,
                        }
                    }
                    SerializedWorkspaceWindowKind::TaskDetail => WindowContent::Task {
                        task_id: &self.task_id,
                    },
                },
                is_dormant: window.is_dormant(),
            }),
        }
    }
}

fn cycle_windows(manager: &WindowManager) -> Vec<CycleWindow> {
    let state = manager.get();
    let window = |window: &Shared<ManagedWindow>| CycleWindow {
        id: window.id.clone(),
        anchor: window.anchor.clone(),
        is_task_detail: window.kind == SerializedWorkspaceWindowKind::TaskDetail,
        is_dormant: window.is_dormant(),
    };
    state.windows.values().map(window).collect()
}

fn terminal_windows(manager: &WindowManager) -> Vec<TerminalWindow> {
    let state = manager.get();
    let windows = state.order.iter().filter_map(|id| state.windows.get(id));
    windows
        .map(|window| TerminalWindow {
            id: window.id.clone(),
            anchor: window.anchor.clone(),
            session_id: window.session_id.clone(),
            kind: window.kind,
            state: window.state,
            z_index: window.z_index,
        })
        .collect()
}

impl PageAround {
    /// Asks at once, whether or not anybody waits for the answer.
    fn ask<Message: Request>(&self, message: Message) -> Answer<Message::Answer> {
        Box::pin(self.windows.ask(message))
    }

    /// Tells the core something it does not answer.
    fn tell<Message: Request>(&self, message: Message) {
        drop(self.windows.ask(message));
    }

    fn focused(&self, manager: &WindowManager) -> Focused {
        let state = manager.get();
        let id = state.focused_window_id.clone();
        let window = id.as_ref().and_then(|id| state.windows.get(id)).cloned();
        let task_id = window
            .as_ref()
            .map(|window| manager.task_id_of(&window.anchor).to_owned());
        Focused {
            is_mounted: self.windows.layers.mounts.is_mounted(manager),
            id,
            window,
            task_id: task_id.unwrap_or_default(),
        }
    }

    /// The sessions and the windows as they are now.
    pub fn with_view<T>(&self, uses: impl FnOnce(&TerminalView<'_>) -> T) -> T {
        let layers = &self.windows.layers;
        let board = self.focused(&layers.board);
        let command = self.focused(&layers.command);
        let monitor = self.focused(&layers.monitor);
        let knowledge_graph = self.focused(&layers.knowledge_graph);
        let workflows = self.focused(&layers.workflows);
        let state = self.stores.replica.get();
        let rows: Vec<Session> = state
            .sessions
            .iter()
            .map(|session| (**session).clone())
            .collect();
        let transient_sessions: IndexMap<String, TransientSessionEntry> = state
            .transient_sessions
            .iter()
            .map(|(key, entry)| {
                let entry = TransientSessionEntry {
                    project_id: entry.project_id.clone(),
                    slot: entry.slot.clone(),
                    session_id: entry.session_id.clone(),
                    branch: entry.branch.clone(),
                };
                (key.clone(), entry)
            })
            .collect();
        let project_id = self.stores.project_id();
        let other_boards = self.stores.board.get().other_board_task_ids();
        uses(&TerminalView {
            layers: TerminalWindowLayers {
                board: board.layer(),
                command: command.layer(),
                monitor: monitor.layer(),
                knowledge_graph: knowledge_graph.layer(),
                workflows: workflows.layer(),
            },
            sessions: &rows,
            session_activity: &state.session_activity,
            active_session_id: state.active_session_id.as_deref(),
            command_bar_visible: state.command_bar_visible,
            transient_sessions: &transient_sessions,
            current_project_id: project_id.as_deref(),
            other_board_task_ids: Some(&other_boards),
            find_session_for_task,
        })
    }

    /// `mayTakeArrivalFocus`
    pub fn may_take_arrival_focus(
        &self,
        session_id: Option<&str>,
        site: ArrivalFocusSite,
        terminal: Option<&HtmlElement>,
    ) -> bool {
        let terminal = terminal.map(|element| BrowserElement(element.clone().into()));
        self.with_view(|view| {
            let arrival = &self.arrival;
            arrival.may_take_arrival_focus(&BrowserPage, view, session_id, site, terminal.as_ref())
        })
    }

    /// `isArrivalClaimed`
    pub fn is_arrival_claimed(&self, session_id: &str) -> bool {
        self.with_view(|view| self.arrival.is_arrival_claimed(session_id, &view.layers))
    }

    /// `claimArrivalFocus`
    pub fn claim_arrival(&self, session_id: Option<&str>) {
        self.with_view(|view| self.arrival.claim_arrival_focus(session_id, &view.layers));
    }
}

/// Functions that each send one message.
macro_rules! asks {
    ($(fn $name:ident($this:ident $(, $argument:ident: $kind:ty)*) -> $answer:ty = $message:expr;)*) => {
        $(fn $name(&self $(, $argument: $kind)*) -> Answer<$answer> {
            let $this = self;
            $this.ask($message)
        })*
    };
}

impl Spawn for PageAround {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.stores.window.parts.spawn.spawn(work);
    }
}

impl Window for PageAround {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        Window::spawn(&*self.stores.window, work);
    }

    fn now(&self) -> i64 {
        self.stores.window.now()
    }

    fn current_project(&self) -> Option<OpenProject> {
        self.stores.window.current_project()
    }

    fn add_toast(&self, toast: Toast) {
        Window::add_toast(&*self.stores.window, toast);
    }

    fn report_failure(&self, area: &'static str, operation: &'static str, error: &CaughtError) {
        Window::report_failure(&*self.stores.window, area, operation, error);
    }

    fn report_failure_with(
        &self,
        area: &'static str,
        operation: &'static str,
        error: &CaughtError,
        contexts: HandledErrorContexts,
    ) {
        Window::report_failure_with(&*self.stores.window, area, operation, error, contexts);
    }

    fn describe_error(&self, error: &CaughtError) -> String {
        self.stores.window.describe_error(error)
    }

    fn failure_text(&self, error: &CaughtError, reason_fallback: Option<&str>) -> FailureText {
        self.stores.window.failure_text(error, reason_fallback)
    }

    fn as_sentence(&self, reason: &str) -> String {
        self.stores.window.as_sentence(reason)
    }
}

impl HooksWindow for PageAround {
    fn current_project_id(&self) -> Option<String> {
        self.stores.project_id()
    }

    fn add_toast(&self, toast: NewToast) {
        self.stores.toasts.add_toast(toast);
    }

    fn open_task(&self, project_id: &str, task_id: &str) {
        HooksWindow::open_task(&self.stores, project_id, task_id);
    }
}

impl WindowFocus for PageAround {
    fn on_blur(&self, run: Box<dyn Fn()>) -> Subscription {
        BrowserPage.on_blur(run)
    }

    fn on_focus(&self, run: Box<dyn Fn()>) -> Subscription {
        BrowserPage.on_focus(run)
    }
}

impl CommandBarWindow for PageAround {
    asks! {
        fn wait_for_command_terminal_restore(this, project_id: &str) -> bool
            = sessions::WaitForCommandTerminalRestore { project_id: project_id.to_owned() };
    }

    fn focus_pop_out(&self, window: &PopOutDescriptor) {
        self.tell(pop_out::Focus {
            descriptor: window.clone(),
        });
    }

    fn leave_settings(&self) -> bool {
        self.stores.configs.leave_settings()
    }

    fn save_command_terminal_open_project(&self, project_id: Option<&str>) {
        self.stores
            .configs
            .save_command_terminal_open_project(project_id);
    }

    fn reconcile_command_terminal_windows(&self) {
        reconcile_command_terminal_windows(&self.command, true);
    }

    fn clear_panel_enter_skip(&self) {
        clear_panel_enter_skip(&self.command);
    }

    fn take_prompt_launch(&self) -> Option<Shared<CommandTerminalPromptLaunch>> {
        self.stores
            .sessions
            .take_command_terminal_prompt_launch(None)
    }

    fn start_board_prompt_in_background(
        &self,
        project_id: &str,
        prompt_id: &str,
        open_panel: Option<OpenPanel>,
    ) {
        let command = self.command.clone();
        let (project_id, prompt_id) = (project_id.to_owned(), prompt_id.to_owned());
        // Its first part runs now, as a call does that nobody waits for.
        drop(command.clone().start(async move {
            start_board_prompt_in_background(
                &command,
                &command.failures,
                ipc_failure_toast_fields,
                &project_id,
                &prompt_id,
                open_panel,
            )
            .await;
        }));
    }

    fn toast_no_terminal_for_board_prompt(&self) {
        toast_no_terminal_for_board_prompt(&self.stores);
    }
}

impl CycleHost for PageAround {
    fn board_windows(&self) -> Vec<CycleWindow> {
        cycle_windows(&self.windows.layers.board)
    }

    fn command_windows(&self) -> Vec<CycleWindow> {
        cycle_windows(&self.windows.layers.command)
    }

    fn focus_board_window(&self, window_id: &str) {
        self.windows.layers.board.focus_window(window_id);
    }

    fn focus_command_window(&self, window_id: &str) {
        self.windows.layers.command.focus_window(window_id);
    }

    fn expanded_command_window_id(&self) -> Option<String> {
        self.windows.layers.command.get().expanded_window_id.clone()
    }

    fn expand_command_window(&self, window_id: &str) {
        self.windows
            .layers
            .command
            .set_expanded_window(Some(window_id));
    }

    fn is_command_layer_mounted(&self) -> bool {
        let layers = &self.windows.layers;
        layers.mounts.is_mounted(&layers.command)
    }

    fn on_workspace_restored(&self, listener: Rc<dyn Fn(&str)>) -> Subscription {
        self.windows
            .layers
            .restores
            .subscribe(move |project_id| listener(project_id))
    }

    fn focused_terminal_session_id(&self) -> Option<String> {
        self.with_view(resolve_focused_window_terminal)?.session_id
    }

    fn is_board_view(&self) -> bool {
        self.stores.board.get().active_view == BoardView::Board
    }

    fn show_board(&self) {
        self.stores.board.set_active_view(BoardView::Board);
    }

    fn show_board_of_task(&self, task_id: &str) {
        self.stores.board.show_board_of_task(task_id);
    }

    fn select_active_session(&self, session_id: &str) {
        self.stores.replica.select_active_session(Some(session_id));
    }

    fn open_task(&self, task_id: &str) {
        let replica = &self.stores.replica;
        replica.set_detail_task_id(Some(task_id), DetailOptions::default());
    }

    fn open_project(&self, project_id: &str) -> LocalBoxFuture<'static, OpenProjectOutcome> {
        Box::pin(self.stores.projects.open_project(project_id))
    }

    fn sidebar_order(&self, projects: &[Project], groups: &[ProjectGroup]) -> Vec<Project> {
        let projects: Vec<Shared<Project>> = projects.iter().cloned().map(Shared::new).collect();
        let groups: Vec<Shared<ProjectGroup>> = groups.iter().cloned().map(Shared::new).collect();
        let ordered = sidebar_visual_order(&group_sidebar_projects(&projects, &groups));
        ordered.iter().map(|project| (**project).clone()).collect()
    }
}

impl TerminalPanelWindow for PageAround {
    fn save_config(&self, patch: &ConfigPatch) {
        self.tell(config::Set {
            config: patch.clone(),
        });
    }

    fn claim_arrival_focus(&self, session_id: Option<&str>) {
        self.claim_arrival(session_id);
    }

    fn run_panel_layout_change(&self, change: Box<dyn FnOnce()>) {
        let panel = web_sys::window()
            .and_then(|window| window.document())
            .and_then(|document| {
                let found = document.query_selector(r#"[data-testid="terminal-panel-container"]"#);
                found.ok().flatten()
            })
            .map(PageElement);
        self.windows
            .layouts
            .run_layout_change(panel.as_ref(), change);
    }

    fn refit_terminals(&self) {
        self.frame.page.resize_terminals();
    }
}

impl FocusedSessionsWindow for PageAround {
    fn board_windows(&self) -> Vec<TerminalWindow> {
        terminal_windows(&self.windows.layers.board)
    }

    fn command_windows(&self) -> Vec<TerminalWindow> {
        terminal_windows(&self.windows.layers.command)
    }

    fn on_windows_changed(&self, changed: Rc<dyn Fn()>) -> Subscription {
        let layers = &self.windows.layers;
        let follow = |manager: &WindowManager| {
            let changed = Rc::clone(&changed);
            manager.store().subscribe(move |_, _| changed())
        };
        let both = (follow(&layers.board), follow(&layers.command));
        Subscription::new(move || drop(both))
    }

    fn set_focused(&self, session_ids: Vec<String>) {
        self.tell(sessions::SetFocused { session_ids });
    }
}

impl MobileStreamsWindow for PageAround {
    asks! {
        fn terminal_streams(this) -> Vec<String> = mobile::GetTerminalStreams {};
    }

    fn on_terminal_streams_changed(&self, hear: Box<dyn Fn(Vec<String>)>) -> Subscription {
        self.windows
            .hear(move |changed: mobile::OnTerminalStreamsChanged| hear(changed.session_ids))
    }
}

impl GitWorkWindow for PageAround {
    asks! {
        fn work_state(this, input: &GitWorkStateInput) -> Option<GitWorkState>
            = git::WorkState { input: input.clone() };
    }

    fn subscribe_diff(&self, folder: &str) {
        self.tell(git::SubscribeDiff {
            worktree_path: folder.to_owned(),
        });
    }

    fn unsubscribe_diff(&self, folder: &str) {
        self.tell(git::UnsubscribeDiff {
            worktree_path: folder.to_owned(),
        });
    }

    fn on_diff_changed(&self, run: Box<dyn Fn(&str)>) -> Subscription {
        self.windows
            .hear(move |changed: git::OnDiffChanged| run(&changed.worktree_path))
    }
}

impl AddProjectWindow for PageAround {
    asks! {
        fn select_folder(this, options: &SelectFolderOptions) -> Option<String>
            = dialog::SelectFolder { options: Some(options.clone()) };
        fn probe_path(this, path: &str) -> ProjectPathProbe = projects::ProbePath { path: path.to_owned() };
        fn ensure_git(this, path: &str) -> ProjectEnsureGitResult = projects::EnsureGit { path: path.to_owned() };
    }

    fn open_project(&self, project_id: &str) -> LocalBoxFuture<'static, bool> {
        let opened = self.stores.projects.open_project(project_id);
        // The store has told the user why a project did not open.
        Box::pin(async move { opened.await == OpenProjectOutcome::Opened })
    }

    fn open_project_by_path(&self, path: &str, name: &str) -> Answer<Option<String>> {
        let overrides = ProjectOpenByPathOverrides {
            name: Some(name.to_owned()),
            ..ProjectOpenByPathOverrides::default()
        };
        let opened = self
            .stores
            .projects
            .open_project_by_path(path, Some(overrides));
        Box::pin(async move {
            opened
                .await
                .map(|project| project.map(|project| project.id.clone()))
        })
    }

    fn is_group_collapsed(&self, group_id: &str) -> Option<bool> {
        let projects = self.stores.projects.get();
        let group = projects.groups.iter().find(|group| group.id == group_id);
        group.map(|group| group.is_collapsed)
    }

    fn set_project_group(&self, project_id: &str, group_id: &str) -> LocalBoxFuture<'static, ()> {
        Box::pin(
            self.stores
                .projects
                .set_project_group(project_id, Some(group_id)),
        )
    }

    fn toggle_group_collapsed(&self, group_id: &str) -> LocalBoxFuture<'static, ()> {
        Box::pin(self.stores.projects.toggle_group_collapsed(group_id))
    }
}

impl BranchSource for PageAround {
    fn current_project_id(&self) -> Option<String> {
        self.stores.project_id()
    }

    fn list_branches(&self, project_id: Option<&str>) -> LocalBoxFuture<'static, BranchesAnswer> {
        self.ask(git::ListBranches {
            project_id: owned(project_id),
        })
    }
}

impl BaseRefWindow for PageAround {
    asks! {
        fn resolve_ref(this, reference: &str, project_id: Option<&str>, fetch_tag: bool) -> GitResolveRefResult
            = git::ResolveRef {
                r#ref: reference.to_owned(),
                project_id: owned(project_id),
                options: Some(GitResolveRefOptions { fetch_tag: Some(fetch_tag) }),
            };
    }
}

impl ProjectPaths for PageAround {
    fn probe_path(
        &self,
        path: &str,
    ) -> LocalBoxFuture<'static, Result<ProjectPathProbe, CaughtError>> {
        AddProjectWindow::probe_path(self, path)
    }
}

impl LoginWindow for PageAround {
    asks! {
        fn login_backlog(this, login_id: &str) -> String
            = accounts::LoginBacklog { login_id: login_id.to_owned() };
    }

    fn platform(&self) -> String {
        self.platform.to_owned()
    }

    fn login_input(&self, login_id: &str, data: &str) {
        self.tell(accounts::LoginInput {
            login_id: login_id.to_owned(),
            data: data.to_owned().into(),
        });
    }

    fn login_resize(&self, login_id: &str, columns: usize, rows: usize) {
        let number = |count: usize| Number::from(u32::try_from(count).unwrap_or(u32::MAX));
        self.tell(accounts::LoginResize {
            login_id: login_id.to_owned(),
            cols: number(columns),
            rows: number(rows),
        });
    }

    fn on_login_output(&self, hear: HearLoginOutput) -> Subscription {
        self.windows
            .hear(move |output: accounts::OnLoginOutput| hear(&output.login_id, &output.data))
    }

    fn clipboard(&self) -> Rc<dyn Clipboard> {
        Rc::new(PageClipboard(self.frame.clone()))
    }
}

impl SettingsWindow for PageAround {
    asks! {
        fn available_shells(this) -> Vec<ShellGetAvailableResultItem> = shell::GetAvailable {};
        fn apply_prompt_change(this, project_path: &str, change: &BoardPromptChange) -> BoardPromptChangeResult
            = board_config::ApplyPromptChange {
                project_path: project_path.to_owned(),
                change: change.clone(),
            };
        fn probe_global(this, combos: &[String]) -> IndexMap<String, KeybindingsProbeGlobalResultValue>
            = keybindings::ProbeGlobal { combos: combos.to_vec() };
    }

    /// The page lists them, not the core.
    fn available_fonts(&self) -> Answer<Vec<String>> {
        Box::pin(self.fonts.list().map(Ok))
    }

    fn track_feature_used(&self, feature: &'static str) {
        self.tell(analytics::TrackFeatureUsed {
            feature: feature.to_owned(),
        });
    }
}
