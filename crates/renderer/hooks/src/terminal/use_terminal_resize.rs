//! The bottom panel's height, and the terminal in it.
//!
//! The panel collapses when the user says so, or while something holds it collapsed. The hold never changes what
//! the user chose.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::core::{queue_effect, schedule_update};
use dioxus::prelude::{MouseEvent, use_context, use_hook};
use indexmap::IndexSet;
use kangentic_shared_types::{ConfigPatch, Number, Session};
use kangentic_ui_kit::drag::Point;
use kangentic_ui_stores::config::ConfigState;
use kangentic_ui_stores::sessions::SessionState;
use kangentic_ui_stores::{Store, Subscription};
use kangentic_ui_stores_board::board::BoardState;
use kangentic_ui_utils_board::terminal::focused_sessions::{
    PanelSessionInput, derive_panel_session_id,
};
use kangentic_ui_utils_text::page::{Frames, Timers};
use kangentic_ui_utils_text::terminal::panel_sessions::{
    PanelSessionsInput, derive_panel_sessions,
};
use serde::Serialize;
use serde_json::{Map, Value, json};
use web_sys::HtmlElement;

use crate::input::panel_drag::{PanelCursor, PanelDrag, press_point, start_panel_drag};
use crate::reactive::{Effect, use_effect_with, use_store};
use crate::terminal::page_element::SizedElement;
use crate::window::{HooksWindow, later};

/// The sessions as plain rows, for the functions that know no store.
pub(crate) fn plain_sessions(state: &SessionState) -> Vec<Session> {
    state
        .sessions
        .iter()
        .map(|session| Session::clone(session))
        .collect()
}

/// The session whose terminal the bottom panel shows, when it has a terminal in the page at all.
pub(crate) fn panel_session_id(
    state: &SessionState,
    other_board_task_ids: &IndexSet<String>,
    project_id: Option<&str>,
    panel_shows_terminal: bool,
) -> Option<String> {
    if !panel_shows_terminal {
        return None;
    }
    let sessions = plain_sessions(state);
    let panel = derive_panel_sessions(&PanelSessionsInput {
        sessions: &sessions,
        current_project_id: project_id,
        dialog_session_ids: &state.dialog_session_ids,
        remote_detail_task_ids: &state.remote_detail_task_ids,
        mobile_terminal_streamed_session_ids: &state.mobile_terminal_streamed_session_ids,
        other_board_task_ids: Some(other_board_task_ids),
    });
    let owned: IndexSet<String> = panel.owned.into_iter().map(str::to_owned).collect();
    derive_panel_session_id(&PanelSessionInput {
        active_session_id: state.active_session_id.as_deref(),
        sessions: &sessions,
        current_project_id: project_id,
        session_activity: &state.session_activity,
        owned_session_ids: Some(&owned),
        other_board_task_ids: Some(other_board_task_ids),
        panel_shows_terminal,
    })
    .map(str::to_owned)
}

/// The session whose terminal the bottom panel shows once it is open.
#[must_use]
pub fn panel_arrival_session_id(
    state: &SessionState,
    board: &BoardState,
    project_id: Option<&str>,
) -> Option<String> {
    panel_session_id(state, &board.other_board_task_ids(), project_id, true)
}

const MIN_HEIGHT: f64 = 100.0;
/// The height of the strip a collapsed panel leaves.
pub const COLLAPSED_HEIGHT: f64 = 36.0;
/// How long after a project switch the panel takes its new height at once. The sidebar does the same.
pub const SWITCH_SNAP_WINDOW_MS: f64 = 250.0;
/// How long the panel's height takes to change.
const HEIGHT_TRANSITION_MS: f64 = 200.0;

/// What becomes of the terminal in the panel when the panel collapses or expands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ContentRevealAction {
    None,
    HideAfterCollapse,
    /// Nothing moves, so nothing would tell when to show it. The panel would stay blank.
    RevealImmediately,
    /// The terminal is built for the height the panel ends at.
    RevealWhenTransitionSettles,
}

#[must_use]
pub fn resolve_content_action(
    was_collapsed: bool,
    is_collapsed: bool,
    is_height_moving: bool,
) -> ContentRevealAction {
    match (was_collapsed, is_collapsed) {
        (false, true) => ContentRevealAction::HideAfterCollapse,
        (true, false) if is_height_moving => ContentRevealAction::RevealWhenTransitionSettles,
        (true, false) => ContentRevealAction::RevealImmediately,
        _ => ContentRevealAction::None,
    }
}

/// What the panel needs of the window around it. Each function is one call.
pub trait TerminalPanelWindow: HooksWindow {
    /// `config.set`, whose answer nobody reads.
    fn save_config(&self, patch: &ConfigPatch);
    /// `ArrivalFocus::claim_arrival_focus`: the terminal that comes next with this session takes the keyboard.
    fn claim_arrival_focus(&self, session_id: Option<&str>);
    /// `TerminalLayouts::run_layout_change` for the element with the test id `terminal-panel-container`. Runs
    /// `change` once, before it returns.
    fn run_panel_layout_change(&self, change: Box<dyn FnOnce()>);
    /// Sends `terminal-panel-resize` to the page: every terminal takes the size of its pane.
    fn refit_terminals(&self);
}

/// What the panel works with. The root makes one and gives it as a context.
#[derive(Clone)]
pub struct TerminalPanelPage {
    pub window: Rc<dyn TerminalPanelWindow>,
    pub board: Store<BoardState>,
    pub sessions: Store<SessionState>,
    pub config: Store<ConfigState>,
    pub timers: Rc<dyn Timers>,
    pub frames: Rc<dyn Frames>,
}

/// What the layout gives the panel at each drawing.
#[derive(Debug, Clone, PartialEq)]
pub struct TerminalPanelGiven<Element> {
    /// `terminal.panelHeight` of the settings.
    pub saved_height: f64,
    /// `terminal.panelCollapsed` of the settings.
    pub saved_collapsed: bool,
    /// The column the panel sits in. Its height bounds the panel's.
    pub content_column: Option<Element>,
    /// The element whose height moves. `None` when the layout draws no panel.
    pub container: Option<Element>,
    /// Holds the panel collapsed, whatever the user chose.
    pub is_force_collapsed: bool,
    /// The panel takes its height at once when this is another one.
    pub switch_key: Option<String>,
}

/// How the panel shows.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
#[expect(clippy::struct_excessive_bools, reason = "the original's answer")]
pub struct TerminalPanel {
    /// Its height when it is not collapsed.
    pub height: f64,
    pub collapsed: bool,
    pub is_resizing: bool,
    /// Whether the terminal is in the page at all.
    pub show_content: bool,
    /// False for the first frame, which moves nothing.
    pub ready: bool,
    /// The panel takes its height at once.
    pub suppress_transition: bool,
}

struct Inner<Element> {
    page: TerminalPanelPage,
    redraw: Rc<dyn Fn()>,
    /// `collapsed` in it is what the user chose.
    state: Cell<TerminalPanel>,
    switch_key: RefCell<Option<String>>,
    saved_height: Cell<f64>,
    is_saved_collapse_adopted: Cell<bool>,
    is_force_collapsed: Cell<bool>,
    /// As the panel was last drawn.
    is_drawn_collapsed: Cell<bool>,
    /// As the content last followed it.
    is_content_collapsed: Cell<bool>,
    available_height: Cell<f64>,
    is_frame_asked: Cell<bool>,
    content_timer: RefCell<Option<Subscription>>,
    snap: Effect<(bool, Option<String>)>,
    column: Effect<Option<Element>>,
}

/// The bottom panel of a window. A clone is the same one.
pub struct TerminalResize<Element>(Rc<Inner<Element>>);

impl<Element> Clone for TerminalResize<Element> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

fn terminal_patch(key: &str, value: Value) -> ConfigPatch {
    let terminal = Map::from_iter([(key.to_owned(), value)]);
    ConfigPatch(Map::from_iter([("terminal".to_owned(), terminal.into())]))
}

impl<Element: SizedElement> TerminalResize<Element> {
    /// `redraw` asks for the next drawing, and may be called at any time.
    #[must_use]
    pub fn new(
        page: TerminalPanelPage,
        given: &TerminalPanelGiven<Element>,
        redraw: Rc<dyn Fn()>,
    ) -> Self {
        let is_collapsed = given.saved_collapsed || given.is_force_collapsed;
        let state = TerminalPanel {
            height: given.saved_height,
            collapsed: given.saved_collapsed,
            is_resizing: false,
            show_content: !is_collapsed,
            ready: false,
            suppress_transition: false,
        };
        Self(Rc::new(Inner {
            redraw,
            state: Cell::new(state),
            switch_key: RefCell::new(given.switch_key.clone()),
            saved_height: Cell::new(given.saved_height),
            is_saved_collapse_adopted: Cell::new(page.config.get().config_loaded),
            is_force_collapsed: Cell::new(given.is_force_collapsed),
            is_drawn_collapsed: Cell::new(is_collapsed),
            is_content_collapsed: Cell::new(is_collapsed),
            available_height: Cell::new(0.0),
            is_frame_asked: Cell::new(false),
            content_timer: RefCell::default(),
            snap: Effect::default(),
            column: Effect::default(),
            page,
        }))
    }

    /// Changes the panel, and asks for a drawing when it is another one now.
    fn change(&self, change: impl FnOnce(&mut TerminalPanel)) {
        let before = self.0.state.get();
        let mut state = before;
        change(&mut state);
        self.0.state.set(state);
        if state != before {
            (self.0.redraw)();
        }
    }

    /// What `run` does to the panel, for something that can outlive it.
    fn weakly(&self, run: impl Fn(&Self) + 'static) -> impl Fn() + 'static {
        let panel = Rc::downgrade(&self.0);
        move || {
            if let Some(inner) = panel.upgrade() {
                run(&Self(inner));
            }
        }
    }

    /// Takes in what is new, and gives how the panel shows. Call it once in each drawing.
    ///
    /// Taking it in here and not after the drawing keeps a height the panel no longer has off the screen.
    #[must_use]
    pub fn draw(&self, given: &TerminalPanelGiven<Element>) -> TerminalPanel {
        let mut state = self.0.state.get();
        if *self.0.switch_key.borrow() != given.switch_key {
            self.0.switch_key.replace(given.switch_key.clone());
            state.suppress_transition = true;
        }
        // Only the first settings that are read count. A toggle saves without telling the store, so what the
        // store has later can be the choice before the last one.
        if self.0.page.config.get().config_loaded && !self.0.is_saved_collapse_adopted.replace(true)
        {
            state.suppress_transition |= given.saved_collapsed != state.collapsed;
            state.collapsed = given.saved_collapsed;
        }
        // A drag saves without telling the store too, so only a value that changes counts.
        if self.0.saved_height.replace(given.saved_height) != given.saved_height
            && given.saved_height >= MIN_HEIGHT
        {
            state.height = given.saved_height;
        }
        self.0.state.set(state);
        TerminalPanel {
            collapsed: state.collapsed || given.is_force_collapsed,
            ..state
        }
    }

    /// Does what follows from a drawing: the effects of the original, in their order.
    pub fn after_draw(&self, given: &TerminalPanelGiven<Element>, drawn: TerminalPanel) {
        self.0.is_force_collapsed.set(given.is_force_collapsed);
        self.0.is_drawn_collapsed.set(drawn.collapsed);
        if !self.0.is_frame_asked.replace(true) {
            let ready = self.weakly(|panel| panel.change(|state| state.ready = true));
            self.0.page.frames.request_frame(Box::new(move |_| ready()));
        }
        let snapped = (drawn.suppress_transition, given.switch_key.clone());
        self.0.snap.update(snapped, |(is_snapping, _)| {
            let ends = self.weakly(|panel| panel.change(|state| state.suppress_transition = false));
            is_snapping.then(|| later(&self.0.page.timers, SWITCH_SNAP_WINDOW_MS, ends))
        });
        self.follow_collapse(given.container.as_ref(), drawn.collapsed);
        self.0
            .column
            .update(given.content_column.clone(), |column| {
                column.as_ref().map(|column| self.follow_column(column))
            });
    }

    fn follow_collapse(&self, container: Option<&Element>, is_collapsed: bool) {
        let was_collapsed = self.0.is_content_collapsed.replace(is_collapsed);
        // The element is asked, not guessed: a panel that waits for a change of height that does not come
        // stays blank.
        let reveal = self.weakly(|panel| {
            if !panel.0.is_drawn_collapsed.get() {
                panel.change(|state| state.show_content = true);
            }
        });
        let is_moving = was_collapsed
            && !is_collapsed
            && container
                .is_some_and(|container| container.after_height_transition(Box::new(reveal)));
        let action = resolve_content_action(was_collapsed, is_collapsed, is_moving);
        if action == ContentRevealAction::None {
            return;
        }
        let waiting = self.0.content_timer.take();
        drop(waiting);
        match action {
            ContentRevealAction::HideAfterCollapse => {
                let hide = self.weakly(|panel| panel.change(|state| state.show_content = false));
                let timer = later(&self.0.page.timers, HEIGHT_TRANSITION_MS, hide);
                self.0.content_timer.replace(Some(timer));
            }
            ContentRevealAction::RevealImmediately => {
                self.change(|state| state.show_content = true)
            }
            ContentRevealAction::RevealWhenTransitionSettles | ContentRevealAction::None => {}
        }
    }

    /// Keeps the panel inside its column, as long as what comes back is held.
    fn follow_column(&self, column: &Element) -> Subscription {
        self.0.available_height.set(column.height());
        let panel = Rc::downgrade(&self.0);
        let last_height = Cell::new(self.0.available_height.get());
        column.on_resize(Box::new(move |height| {
            // Only its width changed.
            if last_height.replace(height) == height {
                return;
            }
            if let Some(inner) = panel.upgrade() {
                inner.available_height.set(height);
                let panel = Self(inner);
                panel.change(|state| state.height = panel.clamp_height(state.height));
            }
        }))
    }

    /// At most half of the column, and never under the least height.
    fn clamp_height(&self, height: f64) -> f64 {
        let available = self.0.available_height.get();
        if available == 0.0 {
            return height.max(MIN_HEIGHT);
        }
        let highest = (available / 2.0).floor() - 4.0;
        height.min(highest).max(MIN_HEIGHT)
    }

    /// The user collapses or expands the panel. It stays collapsed while it is held so, and expands after.
    pub fn toggle_collapse(&self) {
        let page = &self.0.page;
        if self.0.is_content_collapsed.get() && !self.0.is_force_collapsed.get() {
            let project_id = page.window.current_project_id();
            let (sessions, board) = (page.sessions.get(), page.board.get());
            let session_id = panel_arrival_session_id(&sessions, &board, project_id.as_deref());
            page.window.claim_arrival_focus(session_id.as_deref());
        }
        let is_collapsed = !self.0.state.get().collapsed;
        // It names the one field that changes: the store's height may be the one before the last drag.
        page.window
            .save_config(&terminal_patch("panelCollapsed", is_collapsed.into()));
        self.change(|state| state.collapsed = is_collapsed);
    }

    /// The panel goes. A drag that is not over still sizes it and saves the height, as in the original, so the
    /// timers and the column cannot wait for the last clone to be dropped.
    pub fn leave(&self) {
        self.0.snap.end();
        self.0.column.end();
        let waiting = self.0.content_timer.take();
        drop(waiting);
    }

    /// The user took the panel's edge.
    #[must_use]
    pub fn begin_resize(&self, pressed: Point) -> PanelDrag {
        self.change(|state| state.is_resizing = true);
        let start_height = self.0.state.get().height;
        let (moves, releases) = (self.clone(), self.clone());
        PanelDrag {
            cursor: Some(PanelCursor::Row),
            on_move: Box::new(move |at| {
                let height = moves.clamp_height(start_height + (pressed.y - at.y));
                moves.change(|state| state.height = height);
            }),
            on_release: Box::new(move || releases.end_resize()),
        }
    }

    fn end_resize(&self) {
        let height = Number::new(self.0.state.get().height);
        let window = &self.0.page.window;
        window.save_config(&terminal_patch("panelHeight", json!(height)));
        // Each terminal keeps its last picture until its agent has drawn for the new height.
        let panel = self.clone();
        window.run_panel_layout_change(Box::new(move || {
            panel.change(|state| state.is_resizing = false);
            panel.0.page.window.refit_terminals();
        }));
    }
}

/// The panel as `use_terminal_resize` gives it.
#[derive(Clone)]
pub struct ResizablePanel {
    pub shown: TerminalPanel,
    controls: TerminalResize<HtmlElement>,
}

impl ResizablePanel {
    pub fn on_toggle_collapse(&self) {
        self.controls.toggle_collapse();
    }

    pub fn on_resize_start(&self, press: &MouseEvent) {
        start_panel_drag(press, self.controls.begin_resize(press_point(press)));
    }
}

/// The height of the bottom panel, and whether it is collapsed: `useTerminalResize`. The layout calls it once.
#[must_use]
pub fn use_terminal_resize(given: TerminalPanelGiven<HtmlElement>) -> ResizablePanel {
    let page = use_context::<TerminalPanelPage>();
    let controls = use_hook(|| {
        let redraw = schedule_update();
        TerminalResize::new(page, &given, Rc::new(move || redraw()))
    });
    // The first settings that are read are taken in by the drawing that this asks for.
    use_store(&controls.0.page.config, |config| config.config_loaded);
    let leaves = controls.clone();
    use_effect_with((), move |()| {
        Some(Subscription::new(move || leaves.leave()))
    });
    let shown = controls.draw(&given);
    let draws = controls.clone();
    queue_effect(move || draws.after_draw(&given, shown));
    ResizablePanel { shown, controls }
}
