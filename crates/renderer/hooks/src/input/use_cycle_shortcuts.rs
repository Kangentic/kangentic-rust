//! The shortcuts that step to the next or previous running terminal, of this project or of all, and to the next
//! or previous project.
//!
//! A terminal is a task's agent or a Command Terminal. `ui-utils-board`'s `cycle_targets` has the order.

use std::cell::RefCell;
use std::rc::Rc;

use crate::input::cycle_targets::{
    CycleDirection, CycleStepInput, CycleTarget, TerminalCycleListInput, build_terminal_cycle_list,
    cycle_index, cycle_step, project_cycle_order,
};
use dioxus::core::use_hook;
use dioxus::prelude::use_context;
use futures_util::future::LocalBoxFuture;
use kangentic_shared_domain::sessions::is_command_terminal_session;
use kangentic_shared_types::{
    PopOutDescriptor, PopOutProjectParams, Project, ProjectGroup, SessionStatus,
};
use kangentic_ui_stores::pop_out::PopOutState;
use kangentic_ui_stores::projects::{OpenProjectOutcome, ProjectsState};
use kangentic_ui_stores::sessions::SessionState;
use kangentic_ui_stores::{Store, Subscription};
use kangentic_ui_stores_board::board::BoardState;
use kangentic_ui_stores_board::sessions::find_session_for_task;
use kangentic_ui_utils_board::input::overlay_gate::OverlayGate;
use kangentic_ui_utils_board::page::Spawn;
use kangentic_ui_utils_text::page::{Frames, Timers};
use wasm_bindgen::JsCast as _;

use crate::input::Handler;
use crate::input::use_keybinding::{KeybindingOptions, use_keybinding};
use crate::reactive::use_effect_with;
use crate::terminal::use_terminal_resize::{panel_arrival_session_id, plain_sessions};

/// How long a step to a Command Terminal waits for its window.
const COMMAND_WINDOW_WAIT_MS: f64 = 3000.0;
/// How long a step to another project waits for that project's windows.
const PROJECT_LANDING_TIMEOUT_MS: f64 = 10_000.0;

/// What one of the shortcuts steps through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cycle {
    /// The terminals of the open project.
    Terminals(CycleDirection),
    /// The terminals of every project.
    AllTerminals(CycleDirection),
    Projects(CycleDirection),
}

/// The shortcuts and what each does.
pub const CYCLE_ACTIONS: [(&str, Cycle); 6] = [
    (
        "session.cycleNext",
        Cycle::Terminals(CycleDirection::Forward),
    ),
    ("session.cyclePrev", Cycle::Terminals(CycleDirection::Back)),
    (
        "session.cycleAllNext",
        Cycle::AllTerminals(CycleDirection::Forward),
    ),
    (
        "session.cycleAllPrev",
        Cycle::AllTerminals(CycleDirection::Back),
    ),
    (
        "project.cycleNext",
        Cycle::Projects(CycleDirection::Forward),
    ),
    ("project.cyclePrev", Cycle::Projects(CycleDirection::Back)),
];

/// A window of the board or of the Command Terminal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CycleWindow {
    pub id: String,
    /// The task or the slot it is for.
    pub anchor: String,
    /// Whether its kind is `task-detail`.
    pub is_task_detail: bool,
    /// `isWindowDormant`: it is closed, and only its page stays alive.
    pub is_dormant: bool,
}

/// What the shortcuts need of the windows and the stores around them.
pub trait CycleHost: Spawn {
    /// The windows of `boardWindowManager`, in their order.
    fn board_windows(&self) -> Vec<CycleWindow>;
    /// The windows of `commandWindowManager`, in their order.
    fn command_windows(&self) -> Vec<CycleWindow>;
    fn focus_board_window(&self, window_id: &str);
    fn focus_command_window(&self, window_id: &str);
    /// The Command Terminal that fills the panel.
    fn expanded_command_window_id(&self) -> Option<String>;
    fn expand_command_window(&self, window_id: &str);
    /// `isLayerMounted(commandWindowManager)`
    fn is_command_layer_mounted(&self) -> bool;
    /// `onWorkspaceRestored`: tells of each project whose windows are back after a switch.
    fn on_workspace_restored(&self, listener: Rc<dyn Fn(&str)>) -> Subscription;
    /// The session of `ui-utils-board`'s `resolve_focused_window_terminal`.
    fn focused_terminal_session_id(&self) -> Option<String>;
    fn is_board_view(&self) -> bool;
    /// `Board::set_active_view(BoardView::Board)`
    fn show_board(&self);
    /// `Board::show_board_of_task`
    fn show_board_of_task(&self, task_id: &str);
    /// `SessionReplica::select_active_session`
    fn select_active_session(&self, session_id: &str);
    /// `SessionReplica::set_detail_task_id`
    fn open_task(&self, task_id: &str);
    /// `Projects::open_project`
    fn open_project(&self, project_id: &str) -> LocalBoxFuture<'static, OpenProjectOutcome>;
    /// `sidebarVisualOrder(groupSidebarProjects(projects, groups))`
    fn sidebar_order(&self, projects: &[Project], groups: &[ProjectGroup]) -> Vec<Project>;
}

/// The keyboard's focus, as far as terminals go.
pub trait TerminalFocus {
    /// The window whose frame holds what has the focus.
    fn focused_window_id(&self) -> Option<String>;
    fn is_in_terminal(&self) -> bool;
    /// Gives the terminal of a window the focus, when it has one.
    fn focus_window_terminal(&self, window_id: &str);
}

/// The real page.
#[derive(Debug, Clone, Copy, Default)]
pub struct BrowserTerminalFocus;

const FRAME_PREFIX: &str = "window-frame-";

fn page_document() -> Option<web_sys::Document> {
    web_sys::window()?.document()
}

fn focused_ancestor(selector: &str) -> Option<web_sys::Element> {
    page_document()?.active_element()?.closest(selector).ok()?
}

impl TerminalFocus for BrowserTerminalFocus {
    fn focused_window_id(&self) -> Option<String> {
        let frame = focused_ancestor(r#"[data-testid^="window-frame-"]"#)?;
        let test_id = frame.get_attribute("data-testid")?;
        test_id.strip_prefix(FRAME_PREFIX).map(str::to_owned)
    }

    fn is_in_terminal(&self) -> bool {
        focused_ancestor(".xterm").is_some()
    }

    fn focus_window_terminal(&self, window_id: &str) {
        let selector =
            format!(r#"[data-testid="{FRAME_PREFIX}{window_id}"] .xterm-helper-textarea"#);
        let terminal =
            page_document().and_then(|document| document.query_selector(&selector).ok()?);
        if let Some(terminal) =
            terminal.and_then(|terminal| terminal.dyn_into::<web_sys::HtmlElement>().ok())
        {
            // It fails only for an element that is gone, as with the original's `?.focus()`.
            let _ = terminal.focus();
        }
    }
}

/// The bottom panel as the layout draws it now.
#[derive(Clone)]
pub struct CyclePanel {
    /// On screen at all: on the board, and not hidden in the settings.
    pub is_rendered: bool,
    pub is_collapsed: bool,
    /// Collapsed by a task's window or another view. A toggle would then only change what the person set.
    pub is_force_collapsed: bool,
    pub on_toggle_collapse: Rc<dyn Fn()>,
}

/// What the layout gives the shortcuts each time it is drawn.
#[derive(Clone)]
pub struct CycleOptions {
    /// `CommandBar::open`
    pub open_command_bar: Rc<dyn Fn()>,
    /// `CommandBar::close`
    pub close_command_bar: Rc<dyn Fn()>,
    pub panel: CyclePanel,
    /// Whether a page covers the whole app.
    pub is_overlay_showing: bool,
}

/// The stores and the window the shortcuts work on. The root makes one and gives it as a context.
#[derive(Clone)]
pub struct CyclePage {
    pub host: Rc<dyn CycleHost>,
    pub focus: Rc<dyn TerminalFocus>,
    pub timers: Rc<dyn Timers>,
    pub frames: Rc<dyn Frames>,
    pub sessions: Store<SessionState>,
    pub projects: Store<ProjectsState>,
    pub pop_outs: Store<PopOutState>,
    pub board: Store<BoardState>,
    pub overlays: Rc<OverlayGate>,
}

/// A step under way. A quick second press goes on from its target.
struct Landing {
    target: CycleTarget,
    /// What it still waits for. A frame it asked for does nothing once the landing is not the pending one.
    waits: RefCell<Vec<Subscription>>,
}

struct Inner {
    page: CyclePage,
    options: RefCell<CycleOptions>,
    pending: RefCell<Option<Rc<Landing>>>,
    pending_project_id: RefCell<Option<String>>,
}

/// The shortcuts of a window. A clone is the same one.
#[derive(Clone)]
pub struct CycleShortcuts(Rc<Inner>);

impl CycleShortcuts {
    #[must_use]
    pub fn new(page: CyclePage, options: CycleOptions) -> Self {
        Self(Rc::new(Inner {
            page,
            options: RefCell::new(options),
            pending: RefCell::default(),
            pending_project_id: RefCell::default(),
        }))
    }

    /// Takes what the layout was last drawn with.
    pub fn set_options(&self, options: CycleOptions) {
        let before = self.0.options.replace(options);
        drop(before);
    }

    /// Ends a step under way, for a layout that goes.
    pub fn cancel(&self) {
        let landing = self.0.pending.take();
        if let Some(landing) = landing {
            drop(landing.waits.take());
        }
    }

    /// What a shortcut runs. A key that is held steps once.
    #[must_use]
    pub fn handler(&self, cycle: Cycle) -> Handler {
        let this = self.clone();
        Rc::new(move |event| {
            if event.is_repeat() || this.is_held_off() {
                return;
            }
            match cycle {
                Cycle::Terminals(direction) => this.cycle_terminals(false, direction),
                Cycle::AllTerminals(direction) => this.cycle_terminals(true, direction),
                Cycle::Projects(direction) => this.cycle_projects(direction),
            }
        })
    }

    /// How every one of them listens: before the terminal does. While something covers the app a key goes on
    /// untouched, except into a terminal, whose agent would take it for a Tab.
    #[must_use]
    pub fn binding_options(&self) -> KeybindingOptions {
        let this = self.clone();
        KeybindingOptions {
            capture: true,
            when: Some(Rc::new(move |_| {
                !this.is_held_off() || this.page().focus.is_in_terminal()
            })),
            ..KeybindingOptions::default()
        }
    }

    fn page(&self) -> &CyclePage {
        &self.0.page
    }

    fn options(&self) -> CycleOptions {
        self.0.options.borrow().clone()
    }

    fn open_project_id(&self) -> Option<String> {
        let projects = self.page().projects.get();
        projects
            .current_project
            .as_ref()
            .map(|project| project.id.clone())
    }

    fn is_held_off(&self) -> bool {
        self.0.options.borrow().is_overlay_showing
            || self.page().overlays.is_any_overlay_open()
            || !self.page().projects.get().hydrated
    }

    fn is_pending(&self, landing: &Rc<Landing>) -> bool {
        let pending = self.0.pending.borrow();
        pending
            .as_ref()
            .is_some_and(|pending| Rc::ptr_eq(pending, landing))
    }

    fn settle(&self, landing: &Rc<Landing>) {
        drop(landing.waits.take());
        if self.is_pending(landing) {
            self.0.pending.replace(None);
        }
    }

    fn settle_pending(&self) {
        let pending = self.0.pending.borrow().clone();
        if let Some(pending) = pending {
            self.settle(&pending);
        }
    }

    fn begin_landing(&self, target: CycleTarget) -> Rc<Landing> {
        self.settle_pending();
        let landing = Rc::new(Landing {
            target,
            waits: RefCell::default(),
        });
        self.0.pending.replace(Some(Rc::clone(&landing)));
        landing
    }

    fn on_next_frame(
        &self,
        landing: &Rc<Landing>,
        run: impl FnOnce(&Self, &Rc<Landing>) + 'static,
    ) {
        let (this, landing) = (self.clone(), Rc::clone(landing));
        self.page().frames.request_frame(Box::new(move |_| {
            if this.is_pending(&landing) {
                run(&this, &landing);
            }
        }));
    }

    /// Gives a window's terminal the focus on the next frame, and ends the step.
    fn focus_and_settle(&self, landing: &Rc<Landing>, window_id: String) {
        self.on_next_frame(landing, move |this, landing| {
            this.page().focus.focus_window_terminal(&window_id);
            this.settle(landing);
        });
    }

    /// The session of the window with this id, of the board or of the Command Terminal.
    fn session_id_of_window(&self, window_id: &str) -> Option<String> {
        let host = &self.page().host;
        let state = self.page().sessions.get();
        let of_board = host
            .board_windows()
            .into_iter()
            .find(|window| window.id == window_id);
        if let Some(window) = of_board.filter(|window| window.is_task_detail) {
            let session = find_session_for_task(&state.sessions, &window.anchor);
            return session.map(|session| session.id.clone());
        }
        let window = host
            .command_windows()
            .into_iter()
            .find(|window| window.id == window_id)?;
        let project_id = self.open_project_id()?;
        let mut sessions = state.sessions.iter();
        let session = sessions.find(|session| {
            let slot = session
                .command_terminal_slot
                .as_ref()
                .and_then(|slot| slot.as_deref());
            is_command_terminal_session(*session)
                && session.project_id == project_id
                && slot == Some(window.anchor.as_str())
                && session.status != SessionStatus::Exited
        });
        session.map(|session| session.id.clone())
    }

    /// The terminal the person is on.
    fn current_session_id(&self) -> Option<String> {
        if let Some(pending) = self.0.pending.borrow().as_ref() {
            return Some(pending.target.session_id().to_owned());
        }
        let page = self.page();
        let focused = page.focus.focused_window_id();
        if let Some(session_id) =
            focused.and_then(|window_id| self.session_id_of_window(&window_id))
        {
            return Some(session_id);
        }
        // The Command Terminal covers the board, so its window counts even before it has the keyboard.
        if page.sessions.get().command_bar_visible
            && let Some(session_id) = page.host.focused_terminal_session_id()
        {
            return Some(session_id);
        }
        let panel = self.options().panel;
        if panel.is_rendered
            && !panel.is_collapsed
            && let Some(session_id) = panel_arrival_session_id(
                &page.sessions.get(),
                &page.board.get(),
                self.open_project_id().as_deref(),
            )
        {
            return Some(session_id);
        }
        page.host.focused_terminal_session_id()
    }

    fn land(&self, landing: &Rc<Landing>) {
        match &landing.target {
            CycleTarget::Agent {
                session_id,
                task_id,
                ..
            } => self.land_on_agent(landing, session_id, task_id, false),
            CycleTarget::Command { slot, .. } => self.land_on_command_terminal(landing, slot),
        }
    }

    fn land_on_agent(
        &self,
        landing: &Rc<Landing>,
        session_id: &str,
        task_id: &str,
        is_after_view_switch: bool,
    ) {
        let page = self.page();
        let host = &page.host;
        // A task's window and the panel show on the board alone. The options are read again once the layout was
        // drawn with it.
        if !host.is_board_view() && !is_after_view_switch {
            host.show_board();
            let (session_id, task_id) = (session_id.to_owned(), task_id.to_owned());
            self.on_next_frame(landing, move |this, landing| {
                this.land_on_agent(landing, &session_id, &task_id, true);
            });
            return;
        }
        let options = self.options();
        let sessions = page.sessions.get();
        if sessions.command_bar_visible {
            (options.close_command_bar)();
        }
        let mut windows = host.board_windows().into_iter();
        let task_window = windows.find(|window| window.is_task_detail && window.anchor == task_id);
        if let Some(window) = task_window.as_ref().filter(|window| !window.is_dormant) {
            host.focus_board_window(&window.id);
            self.focus_and_settle(landing, window.id.clone());
            return;
        }
        // The panel has tabs of the open board's agents alone, and what it shows is known once that board is drawn.
        let board_before = page.board.get().open_board().map(str::to_owned);
        host.show_board_of_task(task_id);
        if page.board.get().open_board() != board_before.as_deref() {
            let (session_id, task_id) = (session_id.to_owned(), task_id.to_owned());
            self.on_next_frame(landing, move |this, landing| {
                this.land_on_agent(landing, &session_id, &task_id, true);
            });
            return;
        }
        let panel = options.panel;
        let is_on_phone = sessions
            .mobile_terminal_streamed_session_ids
            .iter()
            .any(|streamed| streamed == session_id);
        if task_window.is_none() && panel.is_rendered && !panel.is_force_collapsed && !is_on_phone {
            // First the tab: the panel gives the focus to the one it opens on.
            host.select_active_session(session_id);
            if panel.is_collapsed {
                (panel.on_toggle_collapse)();
            }
        } else {
            host.open_task(task_id);
        }
        self.on_next_frame(landing, |this, landing| this.settle(landing));
    }

    fn land_on_command_terminal(&self, landing: &Rc<Landing>, slot: &str) {
        let page = self.page();
        if !page.sessions.get().command_bar_visible {
            let open = Rc::clone(&self.0.options.borrow().open_command_bar);
            open();
        }
        let deadline = page.timers.now() + COMMAND_WINDOW_WAIT_MS;
        self.retry_command_terminal(landing, slot.to_owned(), deadline);
    }

    /// Tries at each frame until the slot has its window, which the panel makes some frames after it opens.
    fn retry_command_terminal(&self, landing: &Rc<Landing>, slot: String, deadline: f64) {
        self.on_next_frame(landing, move |this, landing| {
            if let Some(window_id) = this.raise_command_window(&slot) {
                this.focus_and_settle(landing, window_id);
            } else if this.page().timers.now() >= deadline {
                this.settle(landing);
            } else {
                this.retry_command_terminal(landing, slot, deadline);
            }
        });
    }

    fn raise_command_window(&self, slot: &str) -> Option<String> {
        let host = &self.page().host;
        if !host.is_command_layer_mounted() {
            return None;
        }
        let window = host
            .command_windows()
            .into_iter()
            .find(|window| window.anchor == slot)?;
        if host
            .expanded_command_window_id()
            .is_some_and(|expanded| expanded != window.id)
        {
            host.expand_command_window(&window.id);
        } else {
            host.focus_command_window(&window.id);
        }
        Some(window.id)
    }

    fn land_in_other_project(&self, target: CycleTarget) {
        let page = self.page();
        let project_id = target.project_id().to_owned();
        let is_agent = matches!(target, CycleTarget::Agent { .. });
        let landing = self.begin_landing(target);
        self.0.pending_project_id.replace(None);
        // The switch closes the Command Terminal either way. For one of its own terminals it opens again there.
        if is_agent {
            page.sessions.set(SessionState::request_hide_command_bar);
        }
        let restored: Rc<RefCell<Option<Subscription>>> = Rc::default();
        let (this, lands, hears) = (self.clone(), Rc::clone(&landing), Rc::clone(&restored));
        let wanted = project_id.clone();
        let listening = page
            .host
            .on_workspace_restored(Rc::new(move |restored_project_id| {
                if restored_project_id != wanted {
                    return;
                }
                drop(hears.take());
                // The windows are back before the layout is drawn with them, so it lands a frame later.
                let wanted = wanted.clone();
                this.on_next_frame(&lands, move |this, landing| {
                    if this.open_project_id().as_ref() == Some(&wanted) {
                        this.land(landing);
                    } else {
                        this.settle(landing);
                    }
                });
            }));
        restored.replace(Some(listening));
        let (this, late) = (self.clone(), Rc::clone(&landing));
        let timeout = Box::new(move || this.settle(&late));
        let timer = page.timers.set_timeout(PROJECT_LANDING_TIMEOUT_MS, timeout);
        let timers = Rc::clone(&page.timers);
        landing.waits.borrow_mut().extend([
            Subscription::new(move || drop(restored.take())),
            Subscription::new(move || timers.clear_timeout(timer)),
        ]);
        let opening = page.host.open_project(&project_id);
        let this = self.clone();
        page.host.spawn(Box::pin(async move {
            if opening.await != OpenProjectOutcome::Opened {
                this.settle(&landing);
            }
        }));
    }

    /// Every project, in the order the sidebar shows them.
    fn project_order(&self) -> Vec<String> {
        let state = self.page().projects.get();
        let projects: Vec<Project> = state
            .projects
            .iter()
            .map(|project| Project::clone(project))
            .collect();
        let groups: Vec<ProjectGroup> = state
            .groups
            .iter()
            .map(|group| ProjectGroup::clone(group))
            .collect();
        let order = project_cycle_order(&projects, &groups, |projects, groups| {
            self.page().host.sidebar_order(projects, groups)
        });
        order.into_iter().map(|project| project.id).collect()
    }

    fn cycle_terminals(&self, is_every_project: bool, direction: CycleDirection) {
        let page = self.page();
        let open_project_id = self.open_project_id();
        // While an earlier press switches to another project, the person is there already.
        let pending = self.0.pending.borrow().clone();
        let switching_to = pending
            .map(|landing| landing.target.project_id().to_owned())
            .filter(|project_id| Some(project_id) != open_project_id.as_ref());
        let is_switching = switching_to.is_some();
        let current_project_id = switching_to.or_else(|| open_project_id.clone());
        let project_ids = if is_every_project {
            self.project_order()
        } else {
            current_project_id.iter().cloned().collect()
        };
        if project_ids.is_empty() {
            return;
        }
        let state = page.sessions.get();
        let pop_outs = page.pop_outs.get();
        let is_command_terminal_detached = |project_id: &&String| {
            pop_outs.is_open(&PopOutDescriptor::CommandTerminal(PopOutProjectParams {
                project_id: (*project_id).clone(),
                project_name: String::new(),
                focus_session_id: None,
            }))
        };
        let elsewhere = project_ids.iter().filter(is_command_terminal_detached);
        let list = build_terminal_cycle_list(&TerminalCycleListInput {
            project_ids: &project_ids,
            sessions: &plain_sessions(&state),
            remote_detail_task_ids: &state.remote_detail_task_ids,
            command_terminals_elsewhere: &elsewhere.cloned().collect(),
        });
        let next = cycle_step(&CycleStepInput {
            list: &list,
            current_session_id: self.current_session_id().as_deref(),
            current_project_id: current_project_id.as_deref(),
            project_ids: &project_ids,
            direction,
        });
        let Some(target) = next.and_then(|next| list.into_iter().nth(next)) else {
            return;
        };
        if !is_switching && Some(target.project_id()) == open_project_id.as_deref() {
            let landing = self.begin_landing(target);
            self.land(&landing);
        } else {
            self.land_in_other_project(target);
        }
    }

    fn cycle_projects(&self, direction: CycleDirection) {
        let order = self.project_order();
        let open_project_id = self.open_project_id();
        // A quick second press goes on from the project the first one opens.
        let opening = self.0.pending_project_id.borrow().clone();
        let is_opening = opening.is_some();
        let from = opening.or_else(|| open_project_id.clone());
        let current = from.and_then(|from| order.iter().position(|project_id| *project_id == from));
        if current.is_some() && order.len() < 2 {
            return;
        }
        let next = cycle_index(order.len(), current, direction);
        let Some(next) = next.and_then(|next| order.into_iter().nth(next)) else {
            return;
        };
        if Some(&next) == open_project_id.as_ref() && !is_opening {
            return;
        }
        self.settle_pending();
        self.0.pending_project_id.replace(Some(next.clone()));
        let opening = self.page().host.open_project(&next);
        let this = self.clone();
        self.page().host.spawn(Box::pin(async move {
            opening.await;
            let mut pending = this.0.pending_project_id.borrow_mut();
            if pending.as_ref() == Some(&next) {
                *pending = None;
            }
        }));
    }
}

/// Listens for the shortcuts as long as the component lives: `useCycleShortcuts`. One component calls it, the
/// layout around every page.
pub fn use_cycle_shortcuts(options: CycleOptions) {
    let first = options.clone();
    let page = use_context::<CyclePage>();
    let cycles = use_hook(|| CycleShortcuts::new(page, first));
    cycles.set_options(options);
    let ends = cycles.clone();
    use_effect_with((), move |()| Some(Subscription::new(move || ends.cancel())));
    for (action_id, cycle) in CYCLE_ACTIONS {
        let handler = cycles.handler(cycle);
        use_keybinding(
            action_id,
            move |event| handler(event),
            cycles.binding_options(),
        );
    }
}
