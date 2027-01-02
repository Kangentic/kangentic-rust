//! The Command Terminal panel, and the shortcuts that step from terminal to terminal.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_port_fixtures::Case;
use kangentic_shared_domain::pop_out::pop_out_instance_key;
use kangentic_shared_types::{
    PopOutDescriptor, PopOutProjectParams, Project, ProjectGroup, Session,
    SpawnTransientSessionResult,
};
use kangentic_ui_hooks::input::use_command_bar::{
    CommandBar, CommandBarDrawn, CommandBarPage, CommandBarWindow, OpenPanel, use_command_bar,
};
use kangentic_ui_hooks::input::use_cycle_shortcuts::{
    CYCLE_ACTIONS, CycleHost, CycleOptions, CyclePage, CyclePanel, CycleShortcuts, CycleWindow,
    TerminalFocus, use_cycle_shortcuts,
};
use kangentic_ui_hooks::input::use_keybinding::{Keybinding, KeybindingOptions};
use kangentic_ui_hooks::ipc_error::ipc_failure_toast_fields;
use kangentic_ui_hooks::projects::use_cross_project_page::{AppPages, CrossProjectPage};
use kangentic_ui_hooks::window::{Answer, HooksWindow};
use kangentic_ui_stores::projects::{OpenProjectOutcome, ProjectsState};
use kangentic_ui_stores::sessions::SessionState;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::{Shared, Store, Subscription, rows};
use kangentic_ui_stores_board::board::BoardState;
use kangentic_ui_stores_board::sessions::{
    CommandTerminalPromptLaunch, CommandTerminalReveal, find_session_for_task,
};
use kangentic_ui_utils_board::board::board_prompt_start::{
    OpenProject, PromptHost, start_board_prompt_in_background, toast_no_terminal_for_board_prompt,
};
use kangentic_ui_utils_board::dictation::dictation_target::{
    FocusedWindow, TerminalView, TerminalWindowLayer, TerminalWindowLayers, WindowContent,
    resolve_focused_window_terminal,
};
use kangentic_ui_utils_board::open::{
    PersistentToastInput, TimedToastInput, Toasts, TransientSessionEntry,
};
use kangentic_ui_utils_board::page::Spawn;
use kangentic_ui_utils_board::renderer_failure::RendererFailures;
use kangentic_ui_utils_text::page::Microtasks as _;
use serde_json::{Value, json};

use crate::check;
use crate::drawing::draw_twice;
use crate::keys::{set_global_config, shortcuts};
use crate::play::{FakeWindow, maybe_text, play, read};

fn command_terminals_of(project_id: &str) -> PopOutDescriptor {
    PopOutDescriptor::CommandTerminal(PopOutProjectParams {
        project_id: project_id.to_owned(),
        project_name: String::new(),
        focus_session_id: None,
    })
}

/// The keys of the windows a step says are open.
fn popped_out(project_ids: &Value) -> Vec<String> {
    let project_ids: Vec<String> = read(project_ids);
    let key = |id: &String| pop_out_instance_key(&command_terminals_of(id));
    project_ids.iter().map(key).collect()
}

pub fn project(id: &str) -> Shared<Project> {
    Shared::new(read(&json!({
        "id": id, "name": format!("Project {id}"), "path": format!("/work/{id}"), "github_url": null,
        "default_agent": "claude", "default_model": null, "default_effort": null, "group_id": null,
        "position": 0, "last_opened": "2026-04-30T00:00:00Z", "created_at": "2026-04-30T00:00:00Z",
    })))
}

fn key_press(key: &str, code: &str, modifiers: &[&str]) -> Value {
    let holds = |name: &str| modifiers.contains(&name);
    json!({
        "key": key, "code": code, "ctrlKey": holds("ctrl"), "metaKey": false, "altKey": false,
        "shiftKey": holds("shift"), "repeat": false,
    })
}

/// The window around the panel. A clone is the same one.
#[derive(Clone)]
struct BarHost {
    window: Rc<FakeWindow>,
    sessions: Store<SessionState>,
    projects: Store<ProjectsState>,
    pages: AppPages,
    is_settings_open: Rc<Cell<bool>>,
    is_enter_skipped: Rc<Cell<bool>>,
}

impl BarHost {
    fn new(window: &Rc<FakeWindow>) -> Self {
        Self {
            window: Rc::clone(window),
            sessions: Store::default(),
            projects: Store::default(),
            pages: pages_of(window),
            is_settings_open: Rc::default(),
            is_enter_skipped: Rc::default(),
        }
    }

    fn page(&self) -> CommandBarPage {
        CommandBarPage {
            window: Rc::new(self.clone()),
            timers: Rc::clone(&self.window) as _,
            sessions: self.sessions.clone(),
            projects: self.projects.clone(),
            pages: self.pages.clone(),
        }
    }
}

impl Toasts for BarHost {
    fn add_toast(&self, toast: TimedToastInput) {
        self.window.note(json!(["toast", toast]));
    }
    fn add_persistent_toast(&self, _toast: PersistentToastInput) -> String {
        unreachable!("no prompt has one")
    }
    fn dismiss_toast(&self, _id: &str) {}
    fn is_toast_shown(&self, _id: &str) -> bool {
        false
    }
}

impl PromptHost for BarHost {
    fn current_project(&self) -> Option<OpenProject> {
        let project = self.projects.get().current_project.clone()?;
        Some(OpenProject {
            id: project.id.clone(),
            name: project.name.clone(),
        })
    }
    fn is_cross_project_page_showing(&self) -> bool {
        self.pages.is_cross_project_page_showing()
    }
    fn is_pop_out_open(&self, instance_key: &str) -> bool {
        self.pages
            .pop_outs
            .get()
            .open_instance_keys
            .contains(instance_key)
    }
    fn spawn_transient(
        &self,
        project_id: &str,
        prompt_id: &str,
    ) -> LocalBoxFuture<'static, Result<SpawnTransientSessionResult, CaughtError>> {
        let input = json!({ "projectId": project_id, "boardPromptId": prompt_id });
        self.window.call("sessions.spawnTransient", &[input])
    }
    fn focus_pop_out(
        &self,
        window: PopOutDescriptor,
    ) -> LocalBoxFuture<'static, Result<bool, CaughtError>> {
        let PopOutDescriptor::CommandTerminal(params) = window else {
            unreachable!("it brings no other window to the front")
        };
        self.window
            .call("popOut.focus", &[json!("command-terminal"), json!(params)])
    }
    fn is_command_bar_visible(&self) -> bool {
        self.sessions.get().command_bar_visible
    }
    fn request_command_terminal_reveal(&self, session: &Session) {
        self.sessions.set(|state| {
            state
                .sessions
                .change(|sessions| sessions.push(Shared::new(session.clone())));
            state.command_terminal_reveal = Some(Shared::new(CommandTerminalReveal {
                project_id: session.project_id.clone(),
                session_id: session.id.clone(),
            }));
        });
    }
}

impl Spawn for BarHost {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.window.spawn(work);
    }
}

impl HooksWindow for BarHost {
    fn current_project_id(&self) -> Option<String> {
        self.projects.get().current_id().map(str::to_owned)
    }
    fn add_toast(&self, toast: NewToast) {
        HooksWindow::add_toast(&*self.window, toast);
    }
    fn open_task(&self, project_id: &str, task_id: &str) {
        self.window.open_task(project_id, task_id);
    }
    fn local_time(&self) -> kangentic_ui_hooks::format::datetime::LocalTime {
        self.window.local_time()
    }
}

impl CommandBarWindow for BarHost {
    fn wait_for_command_terminal_restore(&self, project_id: &str) -> Answer<bool> {
        self.window.call(
            "sessions.waitForCommandTerminalRestore",
            &[json!(project_id)],
        )
    }
    fn focus_pop_out(&self, window: &PopOutDescriptor) {
        drop(PromptHost::focus_pop_out(self, window.clone()));
    }
    fn leave_settings(&self) -> bool {
        let was_open = self.is_settings_open.replace(false);
        if was_open {
            self.window.note(json!(["settings left"]));
        }
        was_open
    }
    fn save_command_terminal_open_project(&self, project_id: Option<&str>) {
        self.window.note(json!(["saved", project_id]));
    }
    fn reconcile_command_terminal_windows(&self) {
        self.window.note(json!(["windows"]));
    }
    fn clear_panel_enter_skip(&self) {
        self.is_enter_skipped.set(false);
    }
    fn take_prompt_launch(&self) -> Option<Shared<CommandTerminalPromptLaunch>> {
        let first = self
            .sessions
            .get()
            .command_terminal_prompt_launches
            .first()
            .cloned()?;
        self.sessions.set(|state| {
            state
                .command_terminal_prompt_launches
                .change(|launches| drop(launches.remove(0)));
        });
        Some(first)
    }
    fn start_board_prompt_in_background(
        &self,
        project_id: &str,
        prompt_id: &str,
        open_panel: Option<OpenPanel>,
    ) {
        let (host, project_id, prompt_id) =
            (self.clone(), project_id.to_owned(), prompt_id.to_owned());
        let mut start: LocalBoxFuture<'static, ()> = Box::pin(async move {
            let failures = RendererFailures::new(String::new);
            let fields = ipc_failure_toast_fields;
            start_board_prompt_in_background(
                &host,
                &failures,
                fields,
                &project_id,
                &prompt_id,
                open_panel,
            )
            .await;
        });
        // An async function of the original runs up to its first wait at once.
        if start.as_mut().poll(&mut Context::from_waker(Waker::noop())) == Poll::Pending {
            self.spawn(start);
        }
    }
    fn toast_no_terminal_for_board_prompt(&self) {
        toast_no_terminal_for_board_prompt(self);
    }
}

pub fn pages_of(window: &Rc<FakeWindow>) -> AppPages {
    let mut pages = AppPages {
        usage: Store::default(),
        monitor: Store::default(),
        knowledge_graph: Store::default(),
        workflows: Store::default(),
        announcements: Store::default(),
        updater: Store::default(),
        pop_outs: Store::default(),
        close: Rc::new(|_| {}),
    };
    let (closes, notes) = (pages.clone(), Rc::clone(window));
    pages.close = Rc::new(move |page| {
        let name = match page {
            CrossProjectPage::Usage => "stats",
            CrossProjectPage::Monitor => "monitor",
            CrossProjectPage::KnowledgeGraph => "knowledge-graph",
            CrossProjectPage::Workflows => "workflows",
        };
        set_page(&closes, name, false);
        notes.note(json!(["page closed", name]));
    });
    pages
}

fn set_page(pages: &AppPages, name: &str, is_open: bool) {
    match name {
        "stats" => drop(pages.usage.set(|state| state.stats_open = is_open)),
        "monitor" => drop(pages.monitor.set(|state| state.monitor_open = is_open)),
        "knowledge-graph" => drop(
            pages
                .knowledge_graph
                .set(|state| state.graph_open = is_open),
        ),
        _ => drop(pages.workflows.set(|state| state.page_open = is_open)),
    }
}

/// The panel in a layout that draws again after every change of what it reads.
#[derive(Clone)]
struct DrawnBar {
    host: BarHost,
    bar: Rc<RefCell<Option<CommandBar>>>,
    drawn: Rc<RefCell<Option<CommandBarDrawn>>>,
    waits: Rc<Cell<bool>>,
}
impl DrawnBar {
    fn draw_soon(&self) {
        if self.bar.borrow().is_none() || self.waits.replace(true) {
            return;
        }
        let this = self.clone();
        self.host.window.queue_microtask(Box::new(move || {
            this.waits.set(false);
            let now = CommandBarDrawn::read(&this.host.sessions.get(), &this.host.projects.get());
            if this.drawn.replace(Some(now.clone())).as_ref() != Some(&now) {
                this.bar().after_draw(&now);
            }
        }));
    }
    fn bar(&self) -> CommandBar {
        self.bar.borrow().clone().unwrap()
    }
}

#[test]
fn the_command_terminal_panel() {
    check("components/command-bar", |case| {
        let window = Rc::new(FakeWindow::default());
        let host = BarHost::new(&window);
        host.projects
            .set(|state| state.current_project = Some(project("a")));
        let drawn = DrawnBar {
            host: host.clone(),
            bar: Rc::default(),
            drawn: Rc::default(),
            waits: Rc::default(),
        };
        let shown = |state: &SessionState| {
            let launches = state.command_terminal_prompt_launches.iter();
            let launches: Vec<String> = launches.map(|launch| launch.prompt_id.clone()).collect();
            let reveal = state.command_terminal_reveal.as_ref();
            let reveal = reveal.map(|reveal| reveal.session_id.clone());
            let (is_open, is_opening) = (state.command_bar_visible, state.command_bar_opening);
            json!(["bar", is_open, is_opening, reveal, launches])
        };
        let last = RefCell::new(shown(&host.sessions.get()));
        let (notes, draws) = (Rc::clone(&window), drawn.clone());
        let of_sessions = host.sessions.subscribe(move |state, _| {
            let now = shown(state);
            if last.replace(now.clone()) != now {
                notes.note(now);
            }
            draws.draw_soon();
        });
        let draws = drawn.clone();
        let of_projects = host.projects.subscribe(move |_, _| draws.draw_soon());
        let (notes, was_open) = (Rc::clone(&window), Cell::new(false));
        let of_updates = host.pages.updater.subscribe(move |state, _| {
            if was_open.replace(state.page_open) != state.page_open {
                notes.note(json!(["updates", state.page_open]));
            }
        });
        let toggle: RefCell<Option<Keybinding>> = RefCell::default();
        let bar = || drawn.bar();
        let steps: Vec<Vec<Value>> = case.argument(0);
        let answers = play(&window, &steps, |name, values| {
            let text = |at: usize| values[at].as_str().unwrap();
            match name {
                "mount" => {
                    drawn.bar.replace(Some(CommandBar::new(host.page())));
                    let keybinding = Keybinding::new(shortcuts(&window), "commandBar.toggle");
                    let toggles = bar();
                    keybinding.update(
                        Rc::new(move |_| toggles.toggle()),
                        KeybindingOptions::default(),
                    );
                    toggle.replace(Some(keybinding));
                    drawn.draw_soon();
                }
                "open" => bar().open(values.first().and_then(Value::as_str)),
                "close" => bar().close(),
                "launch" => bar().launch_board_prompt(text(0), text(1)),
                "press" => window.send("keydown", &key_press("P", "KeyP", &["ctrl", "shift"])),
                "project" => {
                    let open = values[0].as_str().map(project);
                    host.projects.set(|state| state.current_project = open);
                }
                "popped" => {
                    let keys = popped_out(&values[0]);
                    host.pages.pop_outs.set(|state| state.set_open(keys));
                }
                "page" => set_page(&host.pages, text(0), values[1] == true),
                "updates" => {
                    host.pages
                        .updater
                        .set(|state| state.page_open = values[0] == true);
                }
                "settings" => host.is_settings_open.set(values[0] == true),
                "terminals" => {
                    let sessions = rows(values.iter().map(read).collect());
                    host.sessions
                        .set(|state| state.sessions = Shared::new(sessions));
                }
                "reveal" => {
                    let reveal = CommandTerminalReveal {
                        project_id: text(0).to_owned(),
                        session_id: text(1).to_owned(),
                    };
                    host.sessions
                        .set(|state| state.command_terminal_reveal = Some(Shared::new(reveal)));
                }
                "queue" => {
                    host.sessions.set(|state| {
                        state.request_command_terminal_prompt_launch(text(0), text(1))
                    });
                }
                "pending" => {
                    host.sessions
                        .set(|state| state.pending_open_command_terminal = true);
                }
                "reopen" => {
                    host.is_enter_skipped.set(true);
                    host.sessions
                        .set(|state| state.pending_open_command_terminal = true);
                }
                "hide" => drop(host.sessions.set(SessionState::request_hide_command_bar)),
                "visible" => {
                    host.sessions
                        .set(|state| state.command_bar_visible = values[0] == true);
                }
                "skipped" => window.note(json!(["skipped", host.is_enter_skipped.get()])),
                other => panic!("no step {other}"),
            }
        });
        drop((of_sessions, of_projects, of_updates));
        drawn.bar.take();
        answers
    });
}

/// The windows of the board, or those of the Command Terminal.
#[derive(Default)]
struct Windows {
    all: Vec<Value>,
    focused: Option<String>,
    expanded: Option<String>,
}

type Listeners = Rc<RefCell<Vec<(u32, Rc<dyn Fn(&str)>)>>>;

struct CycleWorld {
    window: Rc<FakeWindow>,
    sessions: Store<SessionState>,
    projects: Store<ProjectsState>,
    boards: Store<BoardState>,
    board_of_task: RefCell<IndexMap<String, String>>,
    board: RefCell<Windows>,
    command: RefCell<Windows>,
    is_command_layer_mounted: Cell<bool>,
    is_board_view: Cell<bool>,
    transient: RefCell<IndexMap<String, TransientSessionEntry>>,
    restored: Listeners,
    next_listener: Cell<u32>,
    /// The window the keyboard is in, and whether it is in a terminal.
    focus: RefCell<(Option<String>, bool)>,
}

fn cycle_windows(windows: &Windows, usual_kind: &str) -> Vec<CycleWindow> {
    let window = |window: &Value| CycleWindow {
        id: window["id"].as_str().unwrap().to_owned(),
        anchor: window["anchor"].as_str().unwrap().to_owned(),
        is_task_detail: window["kind"].as_str().unwrap_or(usual_kind) == "task-detail",
        is_dormant: window["parked"] == true || window.get("retainedProjectId").is_some(),
    };
    windows.all.iter().map(window).collect()
}

impl CycleWorld {
    fn new(window: &Rc<FakeWindow>) -> Rc<Self> {
        Rc::new(Self {
            window: Rc::clone(window),
            sessions: Store::default(),
            projects: Store::default(),
            boards: Store::default(),
            board_of_task: RefCell::default(),
            board: RefCell::default(),
            command: RefCell::default(),
            is_command_layer_mounted: Cell::new(false),
            is_board_view: Cell::new(true),
            transient: RefCell::default(),
            restored: Rc::default(),
            next_listener: Cell::new(0),
            focus: RefCell::default(),
        })
    }

    fn page(self: &Rc<Self>) -> CyclePage {
        CyclePage {
            host: Rc::clone(self) as _,
            focus: Rc::clone(self) as _,
            timers: Rc::clone(&self.window) as _,
            frames: Rc::clone(&self.window) as _,
            sessions: self.sessions.clone(),
            projects: self.projects.clone(),
            pop_outs: Store::default(),
            board: self.boards.clone(),
            overlays: Rc::default(),
        }
    }

    fn restored(&self, project_id: &str) {
        let listeners = self.restored.borrow().clone();
        listeners
            .iter()
            .for_each(|(_, listener)| listener(project_id));
    }
}

impl Spawn for CycleWorld {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.window.spawn(work);
    }
}

impl TerminalFocus for CycleWorld {
    fn focused_window_id(&self) -> Option<String> {
        self.focus.borrow().0.clone()
    }
    fn is_in_terminal(&self) -> bool {
        self.focus.borrow().1
    }
    fn focus_window_terminal(&self, window_id: &str) {
        self.window.note(json!(["focus", window_id]));
    }
}

impl CycleHost for CycleWorld {
    fn board_windows(&self) -> Vec<CycleWindow> {
        cycle_windows(&self.board.borrow(), "task-detail")
    }
    fn command_windows(&self) -> Vec<CycleWindow> {
        cycle_windows(&self.command.borrow(), "command-terminal")
    }
    fn focus_board_window(&self, window_id: &str) {
        self.window.note(json!(["board window", window_id]));
        self.board.borrow_mut().focused = Some(window_id.to_owned());
    }
    fn focus_command_window(&self, window_id: &str) {
        self.window.note(json!(["terminal window", window_id]));
        self.command.borrow_mut().focused = Some(window_id.to_owned());
    }
    fn expanded_command_window_id(&self) -> Option<String> {
        self.command.borrow().expanded.clone()
    }
    fn expand_command_window(&self, window_id: &str) {
        self.window.note(json!(["expanded", window_id]));
        let mut command = self.command.borrow_mut();
        command.expanded = Some(window_id.to_owned());
        command.focused = Some(window_id.to_owned());
    }
    fn is_command_layer_mounted(&self) -> bool {
        self.is_command_layer_mounted.get()
    }
    fn on_workspace_restored(&self, listener: Rc<dyn Fn(&str)>) -> Subscription {
        let (id, restored) = (self.next_listener.get(), Rc::clone(&self.restored));
        self.next_listener.set(id + 1);
        restored.borrow_mut().push((id, listener));
        Subscription::new(move || {
            let ended = {
                let mut restored = restored.borrow_mut();
                let place = restored.iter().position(|(known, _)| *known == id);
                place.map(|place| restored.remove(place))
            };
            drop(ended);
        })
    }
    fn focused_terminal_session_id(&self) -> Option<String> {
        let state = self.sessions.get();
        let sessions: Vec<Session> = state
            .sessions
            .iter()
            .map(|session| Session::clone(session))
            .collect();
        let (board, command) = (self.board.borrow(), self.command.borrow());
        let (board_windows, command_windows) = (self.board_windows(), self.command_windows());
        fn layer<'a>(
            is_mounted: bool,
            windows: &'a Windows,
            all: &'a [CycleWindow],
        ) -> TerminalWindowLayer<'a> {
            let focused = all
                .iter()
                .find(|window| Some(&window.id) == windows.focused.as_ref());
            let content = |window: &'a CycleWindow| {
                let raw = windows
                    .all
                    .iter()
                    .find(|raw| raw["id"] == window.id.as_str())
                    .unwrap();
                match (raw["kind"].as_str(), window.is_task_detail) {
                    (Some("conversation"), _) => WindowContent::Conversation,
                    (_, true) => WindowContent::Task {
                        task_id: &window.anchor,
                    },
                    _ => WindowContent::CommandTerminal {
                        slot: &window.anchor,
                    },
                }
            };
            TerminalWindowLayer {
                is_mounted,
                focused_window_id: windows.focused.as_deref(),
                focused_window: focused.map(|window| FocusedWindow {
                    content: content(window),
                    is_dormant: window.is_dormant,
                }),
            }
        }
        let projects = self.projects.get();
        let transient = self.transient.borrow();
        let terminal = resolve_focused_window_terminal(&TerminalView {
            layers: TerminalWindowLayers {
                board: layer(true, &board, &board_windows),
                command: layer(
                    self.is_command_layer_mounted.get(),
                    &command,
                    &command_windows,
                ),
                ..TerminalWindowLayers::default()
            },
            sessions: &sessions,
            session_activity: &IndexMap::new(),
            active_session_id: state.active_session_id.as_deref(),
            command_bar_visible: state.command_bar_visible,
            transient_sessions: &transient,
            current_project_id: projects.current_id(),
            other_board_task_ids: None,
            find_session_for_task,
        });
        terminal?.session_id
    }
    fn is_board_view(&self) -> bool {
        self.is_board_view.get()
    }
    fn show_board(&self) {
        self.window.note(json!(["view", "board"]));
        self.is_board_view.set(true);
    }
    fn show_board_of_task(&self, task_id: &str) {
        let board_id = self.board_of_task.borrow().get(task_id).cloned();
        if board_id.is_some() {
            self.window.note(json!(["board of", task_id]));
            self.boards.set(|state| state.open_board_id = board_id);
        }
    }
    fn select_active_session(&self, session_id: &str) {
        self.window.note(json!(["tab", session_id]));
        self.sessions
            .set(|state| state.active_session_id = Some(session_id.to_owned()));
    }
    fn open_task(&self, task_id: &str) {
        self.window.note(json!(["task", task_id]));
    }
    fn open_project(&self, project_id: &str) -> LocalBoxFuture<'static, OpenProjectOutcome> {
        let answer = self
            .window
            .call::<String>("projects.open", &[json!(project_id)]);
        Box::pin(async move {
            match answer.await.unwrap().as_str() {
                "opened" => OpenProjectOutcome::Opened,
                "missing-path" => OpenProjectOutcome::MissingPath,
                "not-found" => OpenProjectOutcome::NotFound,
                _ => OpenProjectOutcome::Failed,
            }
        })
    }
    /// Each group in its place with its projects in theirs, then the projects of no group.
    fn sidebar_order(&self, projects: &[Project], groups: &[ProjectGroup]) -> Vec<Project> {
        let mut groups = groups.to_vec();
        groups.sort_by(|left, right| left.position.get().total_cmp(&right.position.get()));
        let mut projects = projects.to_vec();
        projects.sort_by(|left, right| left.position.get().total_cmp(&right.position.get()));
        let of_group = |group: &ProjectGroup| {
            let id = group.id.clone();
            let is_in = move |project: &&Project| project.group_id.as_ref() == Some(&id);
            projects.iter().filter(is_in).cloned().collect::<Vec<_>>()
        };
        let has_no_group = |project: &&Project| {
            !groups
                .iter()
                .any(|group| project.group_id.as_ref() == Some(&group.id))
        };
        let grouped = groups.iter().flat_map(of_group);
        grouped
            .chain(projects.iter().filter(has_no_group).cloned())
            .collect()
    }
}

#[test]
fn the_shortcuts_that_step() {
    let play_all = |case: &Case| {
        let start: Value = case.argument(0);
        let window = Rc::new(FakeWindow::default());
        let world = CycleWorld::new(&window);
        let open_project = |id: &Value| {
            world.projects.set(|state| {
                let mut projects = state.projects.iter();
                state.current_project = projects.find(|project| project.id == *id).cloned();
            });
        };
        world.projects.set(|state| {
            state.projects = Shared::new(rows(read(&start["projects"])));
            state.groups = Shared::new(rows(read(&start["groups"])));
            state.hydrated = true;
        });
        open_project(&start["open"]);
        world
            .sessions
            .set(|state| state.sessions = Shared::new(rows(read(&start["sessions"]))));
        let (notes, last) = (Rc::clone(&window), Cell::new(0));
        let hides = world.sessions.subscribe(move |state, _| {
            let now = state.command_bar_hide_nonce;
            if last.replace(now) != now {
                notes.note(json!(["hide asked"]));
            }
        });
        let show_bar = |name: &'static str, is_open: bool| -> Rc<dyn Fn()> {
            let world = Rc::clone(&world);
            Rc::new(move || {
                world.window.note(json!([name]));
                world
                    .sessions
                    .set(|state| state.command_bar_visible = is_open);
            })
        };
        let notes = Rc::clone(&window);
        let options = RefCell::new(CycleOptions {
            open_command_bar: show_bar("open", true),
            close_command_bar: show_bar("close", false),
            panel: CyclePanel {
                is_rendered: true,
                is_collapsed: false,
                is_force_collapsed: false,
                on_toggle_collapse: Rc::new(move || notes.note(json!(["toggle"]))),
            },
            is_overlay_showing: false,
        });
        let page = world.page();
        let overlay = page.overlays.create_overlay_entry();
        let pop_outs = page.pop_outs.clone();
        let cycles = CycleShortcuts::new(page, options.borrow().clone());
        let keys = shortcuts(&window);
        let own = json!({ "hotkeyOverrides": { "session.cyclePrev": "F1", "session.cycleAllPrev": "F2" } });
        set_global_config(&keys.config, &own);
        let bind = |(action, cycle)| {
            let keybinding = Keybinding::new(keys.clone(), action);
            keybinding.update(cycles.handler(cycle), cycles.binding_options());
            keybinding
        };
        let bound = RefCell::new(CYCLE_ACTIONS.map(bind).into_iter().collect::<Vec<_>>());
        let press = |key: &str, code: &str, modifiers: &[&str], more: Option<&Value>| {
            let mut event = key_press(key, code, modifiers);
            if let Some(more) = more {
                event["repeat"] = more["repeat"].clone();
            }
            window.send("keydown", &event);
        };
        let take_windows = |windows: &RefCell<Windows>, values: &[Value]| {
            let mut windows = windows.borrow_mut();
            windows.all = read(&values[0]);
            if let Some(more) = values.get(1) {
                if let Some(focused) = maybe_text(&more["focusedWindowId"]) {
                    windows.focused = Some(focused);
                }
                if let Some(expanded) = maybe_text(&more["expandedWindowId"]) {
                    windows.expanded = Some(expanded);
                }
            }
        };
        let steps: Vec<Vec<Value>> = case.argument(1);
        let answers = play(&window, &steps, |name, values| match name {
            "next" => press("Tab", "Tab", &["ctrl"], values.first()),
            "previous" => press("F1", "F1", &[], None),
            "next of all" => press("Tab", "Tab", &["ctrl", "shift"], None),
            "previous of all" => press("F2", "F2", &[], None),
            "next project" => press("`", "Backquote", &["ctrl"], values.first()),
            "previous project" => press("~", "Backquote", &["ctrl", "shift"], None),
            "panel" => {
                let mut options = options.borrow_mut();
                let panel = &mut options.panel;
                let now = |name: &str, before: bool| values[0][name].as_bool().unwrap_or(before);
                panel.is_rendered = now("rendered", panel.is_rendered);
                panel.is_collapsed = now("collapsed", panel.is_collapsed);
                panel.is_force_collapsed = now("forceCollapsed", panel.is_force_collapsed);
                cycles.set_options(options.clone());
            }
            "overlay" => {
                let mut options = options.borrow_mut();
                options.is_overlay_showing = values[0] == true;
                cycles.set_options(options.clone());
            }
            "dialog" if values[0] == true => overlay.open(),
            "dialog" => overlay.close(),
            "hydrated" => drop(
                world
                    .projects
                    .set(|state| state.hydrated = values[0] == true),
            ),
            "focus" => drop(
                world
                    .focus
                    .replace((maybe_text(&values[0]), values[1] == true)),
            ),
            "project" => open_project(&values[0]),
            "restored" => world.restored(values[0].as_str().unwrap()),
            "board windows" => take_windows(&world.board, values),
            "terminal windows" => take_windows(&world.command, values),
            "layer" => world.is_command_layer_mounted.set(values[0] == true),
            "visible" => {
                world
                    .sessions
                    .set(|state| state.command_bar_visible = values[0] == true);
            }
            "view" => world.is_board_view.set(values[0] == "board"),
            "boards" => {
                let boards: Vec<String> = read(&values[0]);
                world.board_of_task.replace(read(&values[1]));
                let lane = |id: &String| {
                    let lane = json!({ "id": format!("lane-{id}"), "board_id": id });
                    crate::samples::swimlane(&lane).into()
                };
                world.boards.set(|state| {
                    state.swimlanes = Shared::new(boards.iter().map(lane).collect());
                    state.open_board_id = boards.first().cloned();
                });
            }
            "popped" => {
                pop_outs.set(|state| state.set_open(popped_out(&values[0])));
            }
            "state" => {
                for (name, value) in values[0].as_object().unwrap() {
                    if name == "transientSessions" {
                        let entry = |(key, entry): (&String, &Value)| {
                            let text = |name: &str| entry[name].as_str().unwrap().to_owned();
                            let entry = TransientSessionEntry {
                                project_id: text("projectId"),
                                slot: text("slot"),
                                session_id: text("sessionId"),
                                branch: None,
                            };
                            (key.clone(), entry)
                        };
                        let entries = value.as_object().unwrap().iter().map(entry).collect();
                        world.transient.replace(entries);
                        continue;
                    }
                    world.sessions.set(|state| match name.as_str() {
                        "mobileTerminalStreamedSessionIds" => {
                            state.mobile_terminal_streamed_session_ids = Shared::new(read(value));
                        }
                        "remoteDetailTaskIds" => {
                            state.remote_detail_task_ids = Shared::new(read(value))
                        }
                        "activeSessionId" => state.active_session_id = maybe_text(value),
                        "commandBarVisible" => state.command_bar_visible = *value == true,
                        other => panic!("no state {other}"),
                    });
                }
            }
            "unmount" => {
                drop(bound.take());
                cycles.cancel();
            }
            other => panic!("no step {other}"),
        });
        drop(hides);
        answers
    };
    for recording in ["cycle-shortcuts", "newer/cycle-shortcuts"] {
        check(recording, play_all);
    }
}

#[test]
fn the_hooks_of_the_panels_are_drawn() {
    let window = Rc::new(FakeWindow::default());
    let page = BarHost::new(&window).page();
    let keys = shortcuts(&window);
    draw_twice(
        |dom| dom.with_root_context(page).with_root_context(keys),
        || drop(use_command_bar()),
    );

    let page = CycleWorld::new(&window).page();
    let keys = shortcuts(&window);
    draw_twice(
        |dom| dom.with_root_context(page).with_root_context(keys),
        || {
            use_cycle_shortcuts(CycleOptions {
                open_command_bar: Rc::new(|| {}),
                close_command_bar: Rc::new(|| {}),
                panel: CyclePanel {
                    is_rendered: true,
                    is_collapsed: false,
                    is_force_collapsed: false,
                    on_toggle_collapse: Rc::new(|| {}),
                },
                is_overlay_showing: false,
            });
        },
    );
}
