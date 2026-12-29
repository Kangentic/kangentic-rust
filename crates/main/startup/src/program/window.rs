//! The main window: how it is made, and what its events do (`createWindow` of `index.ts`).

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use futures_util::FutureExt as _;
use futures_util::future::{LocalBoxFuture, Shared};
use kangentic_activity_tracking::TimerId;
use kangentic_agent_common::Platform;
use kangentic_analytics::analytics::umami::{PropValue, UmamiProps};
use kangentic_devtools::server::app::NativeMenuKind;
use kangentic_diagnostics::renderer_recovery::{
    RENDERER_RELOAD_MAX, RENDERER_RELOAD_WINDOW_MS, format_host_memory_detail_line,
    is_recoverable_renderer_death,
};
use kangentic_i18n::t;
use kangentic_pop_out::SavedBounds;
use kangentic_shared_domain::browser::GuestKeyInput;
use kangentic_shared_types::{HostMemorySample, Number, Project, ipc};
use serde_json::{Value, json};

use super::app::{MainWindow, NewMainWindow, PopOutHooks, Step, WindowStep, Work};
use super::failures::app_error;
use super::{Program, UncaughtSource};
use crate::quit::clean_up::StepError;
use crate::windows::{MessageBox, MessageKind, computed_window_title};

const DEFAULT_SIZE: (f64, f64) = (1400.0, 900.0);
const MIN_SIZE: (f64, f64) = (964.0, 600.0);
const TRAFFIC_LIGHT_POSITION: (f64, f64) = (12.0, 12.0);
/// How long a window has to stand still before its place is saved.
const BOUNDS_SAVE_DELAY: Duration = Duration::from_millis(500);
/// The other projects open once the first one has its agents back, and this long after the page of the first window
/// has loaded at the latest. The original always waits as long.
const ACTIVATE_ALL_PROJECTS_DELAY: Duration = Duration::from_millis(5000);

/// Says that a page failed again after it was loaded `attempts` times in `minutes`.
#[must_use]
pub fn renderer_gone_message(
    reason: &str,
    attempts: usize,
    minutes: i64,
    memory: Option<&HostMemorySample>,
) -> MessageBox {
    let lines = [
        Some(t!(
            "The window crashed ({crashReason}) and could not recover after {attempts, plural, one {# attempt} other {# attempts}} in {minutes, plural, one {# minute} other {# minutes}}.",
            crashReason = reason,
            attempts = attempts,
            minutes = minutes
        )),
        format_host_memory_detail_line(memory),
        Some(t!(
            "Your agents are still running in the background. Restart Kangentic to reconnect to them."
        )),
    ];
    MessageBox {
        kind: MessageKind::Error,
        title: "Kangentic".to_owned(),
        message: t!("Kangentic's window stopped responding"),
        detail: lines.into_iter().flatten().collect::<Vec<_>>().join("\n\n"),
        buttons: vec![t!("OK")],
        default_button: None,
        cancel_button: None,
    }
}

/// What happens to the main window.
#[derive(Debug, Clone, PartialEq)]
pub enum WindowEvent {
    /// The page painted for the first time.
    ReadyToShow,
    Moved,
    Resized,
    /// The user closes it. It is still there.
    Closes,
    Closed,
    Blurred,
    /// Windows logs off or shuts down, and waits for nobody.
    SessionEnds,
    /// A key, before the page gets it.
    Key(GuestKeyInput),
    /// A right click, with what was under it.
    ContextMenu(Value),
    /// The process that draws the page died. The reason is Chromium's word.
    RendererGone {
        reason: String,
        exit_code: Number,
    },
    FinishedLoading,
}

/// How far the window is made. An event that comes for a later part does nothing: a window whose making failed half
/// way has no more than that.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Made {
    Nothing,
    Frame,
    End,
    Page,
    All,
}

type FirstProject = Shared<LocalBoxFuture<'static, Option<Rc<Project>>>>;

/// One main window, from its making until nobody asks for it any more.
pub(super) struct OpenWindow {
    window: OnceCell<Rc<dyn MainWindow>>,
    made: Cell<Made>,
    saved_bounds: Option<SavedBounds>,
    bounds_timer: Cell<Option<TimerId>>,
    was_shown: Cell<bool>,
    first_project: RefCell<Option<FirstProject>>,
}

/// Takes the events of one window to the program. The window library drops it with the window.
#[derive(Clone)]
pub struct WindowEvents {
    program: Weak<Program>,
    window: Rc<OpenWindow>,
}

impl WindowEvents {
    pub fn send(&self, event: WindowEvent) {
        if let Some(program) = self.program.upgrade() {
            program.window_event(&self.window, event);
        }
    }
}

impl OpenWindow {
    /// Also when it is gone, as long as nobody was told that it closed.
    pub(super) fn window(&self) -> Option<&Rc<dyn MainWindow>> {
        self.window.get()
    }

    fn live(&self) -> Option<&Rc<dyn MainWindow>> {
        self.window.get().filter(|window| !window.is_destroyed())
    }
}

/// Without its own `Number` a width would be written as `1400.0`.
fn number(value: f64) -> Value {
    json!(Number::new(value))
}

impl Program {
    /// The main window, unless it is gone.
    #[must_use]
    pub fn main_window(&self) -> Option<Rc<dyn MainWindow>> {
        self.window.borrow().as_ref()?.live().cloned()
    }

    /// Whether the main window is there and minimized.
    #[must_use]
    pub fn is_window_minimized(&self) -> bool {
        self.main_window()
            .is_some_and(|window| window.is_minimized())
    }

    /// `getPreviewTaskTitle()`: the title of the task whose worktree this preview shows.
    #[must_use]
    pub fn preview_task_title(&self) -> Option<String> {
        self.preview_title
            .get_or_init(|| {
                if !self.facts.is_preview() {
                    return None;
                }
                let folders = self.facts.launch.folder.clone().into_iter();
                folders
                    .chain(self.app.own_folders())
                    .filter(|folder| !folder.is_empty())
                    .find_map(|folder| self.app.preview_task_label(&folder))
            })
            .clone()
    }

    fn page_arguments(&self) -> Vec<String> {
        let mut arguments = vec![self.app.locale_argument()];
        if self.app.is_error_reporting_active() {
            arguments.push("--kangentic-error-reporting".to_owned());
        }
        if self.facts.is_preview() {
            arguments.push("--kangentic-ephemeral".to_owned());
            if let Some(title) = self.preview_task_title().filter(|title| !title.is_empty()) {
                arguments.push(format!(
                    "--kangentic-preview-task-title={}",
                    STANDARD.encode(title)
                ));
            }
        }
        arguments
    }

    fn pop_out_hooks(&self) -> PopOutHooks {
        let (opened, prewarm, background) =
            (self.this.clone(), self.this.clone(), self.this.clone());
        PopOutHooks {
            on_open_set_changed: Box::new(move |keys| {
                if let Some(window) = opened.upgrade().and_then(|program| program.main_window()) {
                    window.send(ipc::POPOUT_CHANGED, &[json!(keys)]);
                }
            }),
            can_prewarm: Box::new(move || {
                prewarm.upgrade().is_some_and(|program| {
                    program.main_window().is_some() && !program.shutdown.is_set()
                })
            }),
            stay_in_background: self.opens_in_background().then(|| {
                Box::new(move || {
                    background
                        .upgrade()
                        .is_some_and(|program| program.is_window_minimized())
                }) as Box<dyn Fn() -> bool>
            }),
        }
    }

    fn opens_in_background(&self) -> bool {
        self.facts.is_dev && self.facts.launch.in_background
    }

    /// `createWindow()`. On an error the window may be there all the same, made as far as it got.
    pub(super) fn create_window(&self) -> Result<(), StepError> {
        if self.main_window().is_some() {
            tracing::error!("[APP] createWindow called with a live main window; ignoring");
            self.track_app_error(
                "duplicateCreateWindow",
                "createWindow called while a live main window already existed",
            );
            return Ok(());
        }
        let (app, facts, program) = (&self.app, &self.facts, self.this());
        let is_mac = facts.platform == Platform::MacOs;
        self.startup_timer.phase("createWindow");
        let saved_bounds = app.saved_window_bounds();
        let open = Rc::new(OpenWindow {
            window: OnceCell::new(),
            made: Cell::new(Made::Nothing),
            saved_bounds,
            bounds_timer: Cell::new(None),
            was_shown: Cell::new(false),
            first_project: RefCell::default(),
        });
        let place = saved_bounds.map(|saved| saved.bounds);
        let new = NewMainWindow {
            position: place.map(|place| (place.x, place.y)),
            size: place.map_or(DEFAULT_SIZE, |place| (place.width, place.height)),
            min_size: MIN_SIZE,
            background_color: app.window_background_color(),
            traffic_light_position: is_mac.then_some(TRAFFIC_LIGHT_POSITION),
            page_arguments: self.page_arguments(),
        };
        let events = WindowEvents {
            program: self.this.clone(),
            window: open.clone(),
        };
        let window = app.create_window(new, events)?;
        let window = open.window.get_or_init(|| window);
        *self.window.borrow_mut() = Some(open.clone());
        let give = |step| app.run_with_window(&program, step, window);

        give(WindowStep::MirrorConsole)?;
        if !is_mac {
            window.set_icon();
        }
        give(WindowStep::ApplyDevTaskbarIdentity)?;
        if is_mac && !facts.is_packaged {
            self.run(Step::SetDockIcon)?;
        }
        open.made.set(Made::Frame);
        app.configure_pop_outs(self.pop_out_hooks())?;
        if self.opens_in_background() {
            self.run(Step::InstallBackgroundPreviewCheck)?;
        }
        open.made.set(Made::End);
        if !self.tool_server_settled.get() {
            tracing::error!("[APP] createWindow ran before the MCP server handle settled");
            self.track_app_error(
                "createWindowBeforeMcpSettled",
                "createWindow ran before startMcpHttpServer settled",
            );
        }
        self.boot_settle.begin();
        give(WindowStep::RegisterMessages)?;
        self.attach_app_nap()?;
        self.run(Step::StartStayAwake)?;
        self.run(Step::StartIdleBrowserSweep)?;
        open.made.set(Made::Page);
        window.load_page()?;
        self.startup_timer.end_phase("createWindow");

        let first_project = self.open_first_project(window);
        if facts.is_dev && !self.previous_run_logged.replace(true) {
            let (first_project, app) = (first_project.clone(), app.clone());
            self.tasks.spawn(Box::pin(async move {
                first_project.await;
                let line = app.previous_run_log_line();
                tracing::info!("{line}");
            }));
        }
        *open.first_project.borrow_mut() = Some(first_project);
        open.made.set(Made::All);
        Ok(())
    }

    /// Only with the first window.
    fn attach_app_nap(&self) -> Result<(), StepError> {
        if self.app_nap_attached.get() {
            return Ok(());
        }
        self.run(Step::SetWriteLockProbe)?;
        self.app_nap_attached.set(true);
        self.run(Step::AttachAppNap)?;
        if self.facts.platform == Platform::MacOs {
            let settled = self.boot_settle.when_settled();
            let program = self.this();
            self.tasks.spawn(Box::pin(async move {
                settled.await;
                if let Err(error) = program.app.begin(&program, Work::CheckAppNap).await {
                    tracing::warn!("[app-nap] The check failed: {error}");
                }
            }));
        }
        Ok(())
    }

    /// Opens the folder the app was started for, or the project that was open last. The opening begins within the call.
    fn open_first_project(&self, window: &Rc<dyn MainWindow>) -> FirstProject {
        let folder = self.facts.launch.named_folder().map(str::to_owned);
        let path = folder
            .clone()
            .or_else(|| self.app.last_opened_project().map(|project| project.path))
            .filter(|path| !path.is_empty());
        let opening = match (folder, path) {
            (Some(folder), _) if self.facts.is_preview() => self.open_preview(folder),
            (_, Some(path)) => self.open_project(window.clone(), path),
            _ => Box::pin(std::future::ready(None)),
        };
        let opening = opening.map(|project| project.map(Rc::new));
        let opening = (Box::pin(opening) as LocalBoxFuture<'static, _>).shared();
        let runs = opening.clone();
        self.tasks.spawn(Box::pin(async move {
            runs.await;
        }));
        opening
    }

    fn open_project(
        &self,
        window: Rc<dyn MainWindow>,
        path: String,
    ) -> LocalBoxFuture<'static, Option<Project>> {
        self.startup_timer.phase("openProjectByPath");
        let opening = self.app.open_project(&path);
        let program = self.this();
        Box::pin(async move {
            let app = &program.app;
            let opened = opening.await;
            program.startup_timer.end_phase("openProjectByPath");
            let opened = opened.and_then(|project| {
                program.startup_timer.mark("project_opened");
                if let Some(project) = project.as_ref().filter(|_| app.is_registered()) {
                    app.start_retrieval(project)?;
                }
                Ok(project)
            });
            opened.unwrap_or_else(|error| {
                if error.to_string().contains(ipc::PROJECT_PATH_MISSING_PREFIX)
                    && !window.is_destroyed()
                {
                    let resolve = |path: &str| program.facts.platform.resolve(&[path]);
                    let last = app.last_opened_project();
                    if let Some(last) = last.filter(|last| resolve(&last.path) == resolve(&path)) {
                        window.send(ipc::PROJECT_PATH_MISSING, &[json!(last)]);
                    }
                }
                tracing::error!("[APP] Failed to preload project: {error}");
                None
            })
        })
    }

    /// A preview never opens the worktree it runs in. It opens a new project made of it, and a second one stands beside.
    fn open_preview(&self, folder: String) -> LocalBoxFuture<'static, Option<Project>> {
        if !self.app.is_registered() {
            tracing::error!(
                "[DEV] Preview has no IPC context; opening no project rather than the worktree"
            );
            return Box::pin(std::future::ready(None));
        }
        let first = self
            .app
            .register_preview_tools(&folder)
            .map(|()| self.app.create_preview_clone(&folder));
        let program = self.this();
        Box::pin(async move {
            program
                .open_preview_clones(&folder, first)
                .await
                .unwrap_or_else(|error| {
                    tracing::error!(
                        "[DEV] Preview clone seeding failed; opening no project rather than the worktree: {error}"
                    );
                    None
                })
        })
    }

    async fn open_preview_clones(
        &self,
        folder: &str,
        first: Result<super::app::Later<String>, StepError>,
    ) -> Result<Option<Project>, StepError> {
        let app = self.app.clone();
        let first = first?.await?;
        let second = app.create_preview_clone(folder).await?;
        let opened = app.open_project(&first).await?;
        self.startup_timer.mark("project_opened");
        if let Some(project) = &opened {
            app.start_retrieval(project)?;
        }
        // One that is not filled is shown as it is.
        self.tasks.spawn(Box::pin(async move {
            if app.fill_preview_clone(&first).await.is_ok() {
                // One that is not filled is shown as it is.
                let _ = app.fill_preview_clone(&second).await;
            }
        }));
        Ok(opened)
    }

    /// `rebuildMainWindow()`: the app outlived its window.
    pub(super) fn rebuild_main_window(&self) -> Result<(), StepError> {
        let made = self.create_window();
        if let Some(window) = self.main_window() {
            let program = self.this();
            for step in [
                WindowStep::UpdateUpdaterWindow,
                WindowStep::UpdateAnnouncementsWindow,
            ] {
                self.app.run_with_window(&program, step, &window)?;
            }
        }
        made
    }

    fn window_event(&self, open: &Rc<OpenWindow>, event: WindowEvent) {
        let Some(window) = open.window.get() else {
            return;
        };
        let least = match event {
            WindowEvent::Key(_)
            | WindowEvent::ReadyToShow
            | WindowEvent::Moved
            | WindowEvent::Resized => Made::Frame,
            WindowEvent::Closes
            | WindowEvent::Closed
            | WindowEvent::Blurred
            | WindowEvent::SessionEnds => Made::End,
            WindowEvent::ContextMenu(_) | WindowEvent::RendererGone { .. } => Made::Page,
            WindowEvent::FinishedLoading => Made::All,
        };
        if open.made.get() < least {
            return;
        }
        match event {
            WindowEvent::ReadyToShow => self.show_first(open, &**window),
            WindowEvent::Moved | WindowEvent::Resized => self.save_bounds_soon(open),
            WindowEvent::Closes => self.run_in_event(Step::DestroyPopOuts),
            WindowEvent::Closed => {
                let mut main = self.window.borrow_mut();
                let was_main = main.take_if(|main| Rc::ptr_eq(main, open));
                drop(main);
                drop(was_main);
                // One listener of the original does both, so a failure of the first skips the second.
                let destroyed = self
                    .run(Step::DestroyLanes)
                    .and_then(|()| self.run(Step::DestroyPopOuts));
                if let Err(error) = destroyed {
                    self.uncaught
                        .report(UncaughtSource::Exception, &*error, false);
                }
            }
            WindowEvent::Blurred => {
                if let Some(window) = self.main_window() {
                    window.send(ipc::TRANSCRIBE_WINDOW_BLUR, &[]);
                }
            }
            WindowEvent::SessionEnds => self.session_ends(),
            WindowEvent::Key(input) => {
                let is_dev_tools_key = input.key == "F12"
                    || (input.control && input.shift && input.key.eq_ignore_ascii_case("i"));
                if !self.facts.is_packaged && input.kind == "keyDown" && is_dev_tools_key {
                    window.toggle_dev_tools();
                }
            }
            WindowEvent::ContextMenu(click) => {
                let is_image = click.get("mediaType").is_some_and(|kind| kind == "image")
                    && click.get("hasImageContents") == Some(&Value::Bool(true));
                let kind = if is_image {
                    NativeMenuKind::Image
                } else {
                    NativeMenuKind::Edit
                };
                self.app.show_context_menu(window, kind, &click);
            }
            WindowEvent::RendererGone { reason, exit_code } => {
                self.renderer_gone(&reason, exit_code)
            }
            WindowEvent::FinishedLoading => self.finished_loading(open, window),
        }
    }

    fn show_first(&self, open: &OpenWindow, window: &dyn MainWindow) {
        if open.was_shown.replace(true) {
            return;
        }
        self.startup_timer.mark("ready_to_show");
        if self.opens_in_background() {
            window.show_minimized_inactive();
            return;
        }
        if !self.facts.is_test && open.saved_bounds.is_none_or(|saved| saved.maximized) {
            window.maximize();
        }
        window.show();
    }

    fn save_bounds_soon(&self, open: &OpenWindow) {
        if let Some(timer) = open.bounds_timer.take() {
            self.timers.clear(timer);
        }
        let program = self.this.clone();
        let timer = self.timers.after(BOUNDS_SAVE_DELAY, move || {
            if let Some(program) = program.upgrade() {
                program.save_bounds();
            }
        });
        open.bounds_timer.set(Some(timer));
    }

    fn save_bounds(&self) {
        let Some(window) = self.main_window().filter(|window| !window.is_minimized()) else {
            return;
        };
        if window.is_maximized() {
            self.save_settings([("windowMaximized", json!(true))]);
            return;
        }
        let bounds = window.bounds();
        let bounds = json!({
            "x": number(bounds.x),
            "y": number(bounds.y),
            "width": number(bounds.width),
            "height": number(bounds.height),
        });
        self.save_settings([("windowBounds", bounds), ("windowMaximized", json!(false))]);
    }

    fn renderer_gone(&self, reason: &str, exit_code: Number) {
        let props = UmamiProps::from([
            ("source".to_owned(), PropValue::from("render-process-gone")),
            ("reason".to_owned(), PropValue::from(reason)),
            ("exitCode".to_owned(), PropValue::from(exit_code)),
        ]);
        self.usage.track_event("app_error", Some(props));
        if !is_recoverable_renderer_death(reason) {
            return;
        }
        let Some(window) = self.main_window() else {
            return;
        };
        if self.reload_gate.try_reload(self.now()) {
            self.run_in_event(Step::ArmWindowReload);
            if let Err(error) = window.load_page() {
                self.uncaught
                    .report(UncaughtSource::Exception, &*error, false);
            }
            return;
        }
        if self.facts.is_test {
            return;
        }
        let shown = self
            .app
            .show_message(Some(&window), self.renderer_gone_message(reason));
        self.tasks.spawn(Box::pin(async move {
            if let Err(error) = shown.await {
                tracing::error!(
                    "[APP] Failed to show the renderer-recovery-failed dialog: {error}"
                );
            }
        }));
    }

    fn renderer_gone_message(&self, reason: &str) -> MessageBox {
        renderer_gone_message(
            reason,
            RENDERER_RELOAD_MAX,
            RENDERER_RELOAD_WINDOW_MS / 60_000,
            self.app.last_memory_sample().as_ref(),
        )
    }

    fn finished_loading(&self, open: &OpenWindow, window: &Rc<dyn MainWindow>) {
        self.startup_timer.mark("did_finish_load");
        let main = self.window.borrow().clone();
        if let Some(main) = main.as_ref().and_then(|main| main.window.get()) {
            let folder = self.facts.launch.folder.as_deref();
            let label = if self.facts.is_dev {
                "Kangentic (dev)"
            } else {
                "Kangentic"
            };
            main.set_title(&computed_window_title(
                label,
                folder,
                || self.preview_task_title(),
                || {
                    self.app
                        .worktree_task_number(folder.filter(|folder| !folder.is_empty())?)
                },
            ));
        }
        let Some(first_project) = open.first_project.borrow().clone() else {
            return;
        };
        let (program, window) = (self.this(), window.clone());
        self.tasks.spawn(Box::pin(async move {
            let project = first_project.await;
            program.startup_timer.finish();
            if let Some(project) = project.filter(|_| !window.is_destroyed()) {
                window.send(ipc::PROJECT_AUTO_OPENED, &[json!(*project)]);
            }
            program.activate_all_projects_soon();
            program.boot_settle.note_window_loaded();
        }));
    }

    /// Only once, however often a page loads.
    fn activate_all_projects_soon(&self) {
        if self.activation_scheduled.replace(true) {
            return;
        }
        let first_opened = self.boot_settle.first_work_done();
        self.activation_work
            .set(Some(self.boot_settle.track_work()));
        let program = self.this.clone();
        let timer = self.timers.after(ACTIVATE_ALL_PROJECTS_DELAY, move || {
            if let Some(program) = program.upgrade() {
                program.activate_all_projects();
            }
        });
        self.activation_timer.set(Some(timer));
        let program = self.this.clone();
        self.tasks.spawn(Box::pin(async move {
            first_opened.await;
            if let Some(program) = program.upgrade() {
                program.activate_all_projects();
            }
        }));
    }

    /// The second call does nothing, and none does once the app quits.
    fn activate_all_projects(&self) {
        let Some(timer) = self.activation_timer.take() else {
            return;
        };
        self.timers.clear(timer);
        let boot_work = self.activation_work.take();
        let program = self.this();
        self.startup_timer.phase("activateAllProjects");
        let activated = self.app.begin(&program, Work::ActivateAllProjects);
        self.tasks.spawn(Box::pin(async move {
            if let Err(error) = activated.await {
                tracing::error!("[APP] Failed to activate all projects: {error}");
            }
            program.startup_timer.end_phase("activateAllProjects");
            drop(boot_work);
        }));
    }

    pub(super) fn track_app_error(&self, source: &str, message: &str) {
        self.usage
            .track_event("app_error", Some(app_error(source, message)));
    }
}
