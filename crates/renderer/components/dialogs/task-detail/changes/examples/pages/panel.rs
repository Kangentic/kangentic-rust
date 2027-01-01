//! The whole panel on the stage, with the app that it needs around it.

use std::cell::RefCell;
use std::future::pending;
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::future::LocalBoxFuture;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::*;
use kangentic_ui_app::frame::{Frame, FrameHost, FrameMemory, FramePage, FrameParts};
use kangentic_ui_board::browser_page::BrowserFrames;
use kangentic_ui_changes::changes_panel::{ChangesGitTarget, ChangesPanel};
use kangentic_ui_changes_list::outside::{Outside, use_outside_provider};
use kangentic_ui_common::tab_focus::PageTimers;
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_hooks::git::use_base_ref_kind::BaseRefs;
use kangentic_ui_hooks::git::use_git_work_state::{GitWorkStates, GitWorkWindow};
use kangentic_ui_hooks::input::panel_drag::PanelCursor;
use kangentic_ui_hooks::reactive::use_memo_with;
use kangentic_ui_hooks::window::{HooksWindow, WindowFocus};
use kangentic_ui_pop_out::app::{PopOutApp, PopOutParts, use_pop_out_app_provider};
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::window::Answer;
use kangentic_ui_stores_board::board::BoardView;
use kangentic_ui_stores_board::sessions::PaneViewMode;
use kangentic_ui_stores_board::{Running, Shared, Store, Subscription, start};
use kangentic_ui_task_detail::app::{TaskDetailPage, use_task_detail_app_provider};
use kangentic_ui_utils_text::page::{TimerId, Timers};
use serde_json::{Value, json};

use crate::quiet_app::quiet_app;
use crate::shared::{FakeApp, FakeWindow, Host};
use crate::stage::{Notes, PROPS, Shown, Stage, given, now, set_prop, text};

/// Whose choices the panel's are.
const ENTITY: &str = "page";

type HearsFolder = Rc<dyn Fn(&str)>;

/// Who hears that something changed in a folder.
#[derive(Clone, Default)]
pub struct Folders(Rc<RefCell<Vec<HearsFolder>>>);

impl Folders {
    fn hear(&self, run: HearsFolder) -> Subscription {
        self.0.borrow_mut().push(Rc::clone(&run));
        let hears = Rc::clone(&self.0);
        Subscription::new(move || hears.borrow_mut().retain(|other| !Rc::ptr_eq(other, &run)))
    }

    pub fn tell(&self, folder: &str) {
        let hears = self.0.borrow().clone();
        hears.iter().for_each(|run| run(folder));
    }
}

impl Host for Stage {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.screens.spawn(work);
    }

    fn set_timer(&self, delay_ms: u32, ring: Box<dyn FnOnce()>) -> u64 {
        let screens = self.screens.clone();
        let ring = move || {
            let _screens = screens.enter();
            ring();
        };
        let timer = self.timers.set_timeout(f64::from(delay_ms), Box::new(ring));
        u64::from(timer)
    }

    fn clear_timer(&self, timer: u64) {
        if let Ok(timer) = TimerId::try_from(timer) {
            self.timers.clear_timeout(timer);
        }
    }
}

/// The page, as a task's window sees it.
pub struct PanelPage(pub Rc<Stage>);

impl Timers for PanelPage {
    fn now(&self) -> f64 {
        self.0.timers.now()
    }

    fn set_timeout(&self, delay_ms: f64, run: Box<dyn FnOnce()>) -> TimerId {
        self.0.timers.set_timeout(delay_ms, run)
    }

    fn clear_timeout(&self, timer: TimerId) {
        self.0.timers.clear_timeout(timer);
    }
}

impl TaskDetailPage for PanelPage {
    fn write_clipboard(&self, text: &str) {
        self.0.note("clipboard", json!([text]));
    }

    fn copy_text(&self, text: &str) -> LocalBoxFuture<'static, Result<(), CaughtError>> {
        self.write_clipboard(text);
        Box::pin(std::future::ready(Ok(())))
    }

    fn refit_terminals(&self) {}

    fn next_frame(&self, _: Box<dyn FnOnce()>) -> Subscription {
        Subscription::new(|| {})
    }
}

impl Outside for Stage {
    fn on_diff_changed(&self, run: Box<dyn Fn()>) -> Subscription {
        self.folders.hear(Rc::new(move |_| run()))
    }

    fn local_time(&self) -> LocalTime {
        LocalTime::at(now())
    }
}

/// What the state of a checkout asks: the main process as the fake window does, and the changes of a folder here.
struct GitWindow {
    stage: Rc<Stage>,
    window: Rc<FakeWindow>,
}

impl kangentic_ui_utils_board::page::Spawn for GitWindow {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.stage.screens.spawn(work);
    }
}

impl HooksWindow for GitWindow {
    fn current_project_id(&self) -> Option<String> {
        None
    }

    fn add_toast(&self, toast: NewToast) {
        HooksWindow::add_toast(&*self.stage, toast);
    }

    fn open_task(&self, _: &str, _: &str) {}

    fn local_time(&self) -> LocalTime {
        LocalTime::at(now())
    }
}

/// Nobody leaves this window.
impl WindowFocus for GitWindow {
    fn on_blur(&self, _: Box<dyn Fn()>) -> Subscription {
        Subscription::new(|| {})
    }

    fn on_focus(&self, _: Box<dyn Fn()>) -> Subscription {
        Subscription::new(|| {})
    }
}

impl GitWorkWindow for GitWindow {
    fn work_state(&self, input: &GitWorkStateInput) -> Answer<Option<GitWorkState>> {
        self.window.work_state(input)
    }

    fn subscribe_diff(&self, folder: &str) {
        self.window.subscribe_diff(folder);
    }

    fn unsubscribe_diff(&self, folder: &str) {
        self.window.unsubscribe_diff(folder);
    }

    fn on_diff_changed(&self, run: Box<dyn Fn(&str)>) -> Subscription {
        self.stage.folders.hear(Rc::from(run))
    }
}

/// The frame around the panel. Only the checks of a pull request ask it anything.
struct Around(Rc<Stage>);

impl FrameHost for Around {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "milliseconds since 1970 fit"
    )]
    fn now(&self) -> i64 {
        now() as i64
    }

    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.0.screens.spawn(work);
    }

    fn add_toast(&self, toast: NewToast) -> String {
        HooksWindow::add_toast(&*self.0, toast);
        String::new()
    }

    fn report_failure(&self, area: &'static str, operation: &'static str, _: &CaughtError) {
        self.0.report(area, operation);
    }

    fn update_config(&self, _: ConfigPatch) -> Running<Result<ConfigSetResult, CaughtError>> {
        start(|rest| self.0.screens.spawn(rest), pending())
    }

    fn relocate_project(
        &self,
        _: &str,
        _: &str,
        _: ProjectRelocateOptions,
    ) -> Running<Result<ProjectRelocateResult, CaughtError>> {
        start(|rest| self.0.screens.spawn(rest), pending())
    }

    fn restart_to_update(&self) -> Running<Option<UpdateInstallAnswer>> {
        start(|rest| self.0.screens.spawn(rest), pending())
    }

    fn leave_settings(&self) -> bool {
        false
    }

    fn leave_unhandled(&self, _: &CaughtError) {}
    fn set_active_view(&self, _: BoardView) {}
    fn load_ssh_hosts(&self) {}
    fn set_divider_ratio(&self, _: &str, _: f64) {}
    fn focus_top_board_terminal(&self) {}
}

impl FramePage for Around {
    fn on_resize(&self, _: Box<dyn Fn()>) -> Subscription {
        Subscription::new(|| {})
    }

    fn set_body_cursor(&self, _: PanelCursor) {}
    fn resize_terminals(&self) {}
}

fn frame_of(stage: &Rc<Stage>, fake: &FakeApp) -> Frame {
    let (around, app) = (Rc::new(Around(Rc::clone(stage))), &fake.app);
    Frame::new(FrameParts {
        host: around.clone(),
        page: around,
        core: app.core.clone(),
        pushes: quiet_app().pushes.clone(),
        timers: Rc::new(PageTimers::default()),
        frames: Rc::new(BrowserFrames::here()),
        board: app.board.store().clone(),
        sessions: app.sessions.store().clone(),
        configs: app.configs.store().clone(),
        projects: app.projects.clone(),
        toasts: fake.toasts.store().clone(),
        updater: Store::default(),
        memory: FrameMemory::default(),
    })
}

/// An app in which nothing happens but what the stage's main process is asked.
fn pop_outs_of(fake: &FakeApp) -> PopOutApp {
    let quiet = quiet_app();
    PopOutApp::new(PopOutParts {
        core: fake.app.core.clone(),
        sessions: quiet.sessions.clone(),
        board: quiet.board.clone(),
        stores: Rc::clone(&quiet.stores),
        windows: Rc::clone(&quiet.windows),
        screens: Rc::clone(&quiet.screens),
        pushes: Rc::clone(&quiet.pushes),
        page: Rc::clone(&quiet.page),
        focused_terminals: Rc::clone(&quiet.focused_terminals),
        webgl: quiet.webgl.clone(),
        is_mac: false,
    })
}

/// Gives the components below what the panel and its parts ask for.
pub fn use_app_around(shown: &Shown) {
    let Shown { stage, fake, .. } = shown;
    use_context_provider(|| frame_of(stage, fake));
    use_pop_out_app_provider(|| pop_outs_of(fake));
    use_task_detail_app_provider(|| fake.app.clone());
    use_outside_provider(|| Rc::<Stage>::clone(stage));
    use_context_provider(|| BaseRefs::new(fake.window.clone()));
    use_context_provider(|| {
        let window = GitWindow {
            stage: Rc::clone(stage),
            window: Rc::clone(&fake.window),
        };
        GitWorkStates::new(Rc::new(window), Rc::new(PageTimers::default()))
    });
}

/// What the store of the sessions holds for the panel, by the names a walk uses.
pub fn kept(fake: &FakeApp) -> Value {
    let state = fake.app.sessions.get();
    json!({
        "file": state.changes_selected_file.get(ENTITY),
        "group": state.changes_selected_group.get(ENTITY),
        "commit": state.changes_selected_commit.get(ENTITY).cloned().flatten(),
        "scope": state.changes_scope.get(ENTITY),
        "viewed": state.changes_viewed_files.get(ENTITY).map(|files| files.iter().cloned().collect::<Vec<_>>()),
        "treeWidth": state.changes_file_tree_width.get(ENTITY),
        "historyHeight": state.changes_history_height.get(ENTITY),
    })
}

/// Puts what a walk says about those in the store, each through its action.
pub fn keep(fake: &FakeApp, state: &Value) {
    let sessions = &fake.app.sessions;
    if let Some(file) = given::<Option<String>>(state, "file") {
        sessions.set_changes_selected_file(ENTITY, file.as_deref(), given(state, "group"));
    }
    if let Some(commit) = given::<Option<String>>(state, "commit") {
        sessions.set_changes_selected_commit(ENTITY, commit.as_deref());
    }
    if let Some(scope) = given(state, "scope") {
        sessions.set_changes_scope(ENTITY, scope);
    }
    for path in given::<Vec<String>>(state, "viewed").into_iter().flatten() {
        sessions.toggle_changes_file_viewed(ENTITY, &path);
    }
    if let Some(width) = given(state, "treeWidth") {
        sessions.set_changes_file_tree_width(ENTITY, width);
    }
    if let Some(height) = given(state, "historyHeight") {
        sessions.set_changes_history_height(ENTITY, height);
    }
}

fn target_of(props: &Value) -> Option<ChangesGitTarget> {
    let target = props.get("gitTarget")?;
    Some(ChangesGitTarget {
        target: given(target, "target")?,
        project_id: given(target, "projectId").flatten(),
        session_id: given(target, "sessionId").flatten(),
    })
}

#[component]
pub fn Panel() -> Element {
    let Notes(stage) = use_context();
    let props = PROPS();
    let task = use_memo_with(given::<Task>(&props, "task"), |task| {
        task.clone().map(Shared::new)
    });
    let completed_changes = use_memo_with(
        given::<GitTaskChangesResult>(&props, "completedChanges"),
        |changes| changes.clone().map(Shared::new),
    );
    let switches = given::<bool>(&props, "switches").unwrap_or(false);
    let (expands, collapses) = (Rc::clone(&stage), stage);
    let expand = use_callback(move |()| {
        expands.note("expand", json!([]));
        set_prop("panelMode", json!("expanded"));
    });
    let collapse = use_callback(move |()| {
        collapses.note("collapse", json!([]));
        set_prop("panelMode", json!("split"));
    });
    let panel_mode = given::<String>(&props, "panelMode").map(|mode| match mode.as_str() {
        "expanded" => PaneViewMode::Expanded,
        _ => PaneViewMode::Split,
    });
    rsx! {
        ChangesPanel {
            entity_id: ENTITY,
            git_target: target_of(&props),
            showing: given(&props, "showing").unwrap_or(true),
            is_focused: given(&props, "isFocused").unwrap_or(true),
            scroll_key: given::<String>(&props, "scrollKey"),
            project_path: text(&props, "projectPath", "/mock/project"),
            worktree_path: given::<Option<String>>(&props, "worktreePath").flatten(),
            base_branch: text(&props, "baseBranch", "main"),
            empty_message: given::<String>(&props, "emptyMessage"),
            panel_mode,
            on_expand: switches.then_some(expand),
            on_collapse: switches.then_some(collapse),
            pane_settle_count: given(&props, "paneSettleCount").unwrap_or(0),
            task,
            completed_changes,
            pop_out_params: given::<PopOutTaskParams>(&props, "popOutParams"),
            file_pop_out_params: given::<PopOutTaskParams>(&props, "filePopOutParams"),
        }
    }
}
