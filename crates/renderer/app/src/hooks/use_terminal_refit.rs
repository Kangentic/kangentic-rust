//! Fits a pane's terminal to it again when the pane has another size.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use dioxus::core::use_hook;
use kangentic_ui_common::page::{self, Listener};
use kangentic_ui_hooks::reactive::use_effect_with;
use kangentic_ui_hooks::terminal::page_element::SizedElement;
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_utils_text::page::{TimerId, Timers};
use kangentic_ui_window_manager::terminal::browser::PageElement;
use serde::Serialize;
use web_sys::HtmlElement;

use crate::terminal_page::use_terminal_page;

/// How long a pane has to keep its size before its terminal and the program in it take it.
pub const OBSERVER_REFIT_DEBOUNCE_MS: f64 = 200.0;
/// The same after the page told every terminal to take its pane's size.
pub const PANEL_EVENT_REFIT_DEBOUNCE_MS: f64 = 50.0;
/// How long after the last such event a panel that moves counts as still.
const DEFERRED_RESIZE_SETTLE_MS: f64 = 800.0;

/// Whether a new size of the pane fits the terminal by itself.
#[must_use]
pub const fn should_observer_schedule_refit(
    defer_container_resize: bool,
    manager_resize_in_progress: bool,
) -> bool {
    !defer_container_resize && !manager_resize_in_progress
}

/// What a wait does when it is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum RefitTimerAction {
    Fit,
    /// The user began to drag an edge meanwhile.
    WaitForGesture,
}

#[must_use]
pub const fn resolve_refit_timer_action(
    scheduled_by_observer: bool,
    manager_resize_in_progress: bool,
) -> RefitTimerAction {
    if scheduled_by_observer && manager_resize_in_progress {
        RefitTimerAction::WaitForGesture
    } else {
        RefitTimerAction::Fit
    }
}

/// What a pane does when the page tells every terminal to take its pane's size.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum PanelResizeAction {
    ImmediateFitFlush,
    DebouncedFit {
        delay_ms: f64,
        schedule_settle_cleanup: bool,
    },
}

#[must_use]
pub const fn resolve_panel_resize_action(
    defer_container_resize: bool,
    immediate_panel_resize: bool,
    in_layout_landing: bool,
) -> PanelResizeAction {
    if immediate_panel_resize || in_layout_landing {
        return PanelResizeAction::ImmediateFitFlush;
    }
    PanelResizeAction::DebouncedFit {
        delay_ms: if defer_container_resize {
            0.0
        } else {
            PANEL_EVENT_REFIT_DEBOUNCE_MS
        },
        schedule_settle_cleanup: defer_container_resize,
    }
}

/// How a pane takes a new size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RefitOptions {
    pub enabled: bool,
    /// The pane is in a panel that moves: only the page's word counts, not the size on the way.
    pub defer_container_resize: bool,
    /// Take the size at the page's word at once.
    pub immediate_panel_resize: bool,
}

impl Default for RefitOptions {
    fn default() -> Self {
        Self {
            enabled: true,
            defer_container_resize: false,
            immediate_panel_resize: false,
        }
    }
}

/// The terminal of the pane.
#[derive(Clone)]
pub struct RefitTerminal {
    /// Whether it is there yet.
    pub is_initialized: Rc<Cell<bool>>,
    pub fit: Rc<dyn Fn()>,
    /// Sends the terminal's size now instead of in a moment.
    pub flush_resize: Rc<dyn Fn()>,
    /// Runs once a panel that moved is still.
    pub on_deferred_resize_settled: Option<Rc<dyn Fn()>>,
}

/// What a pane asks of the window around it.
pub struct RefitWindow {
    pub timers: Rc<dyn Timers>,
    /// Whether the user drags an edge now.
    pub is_resize_in_progress: Box<dyn Fn() -> bool>,
    /// Whether a layout change is landing around the pane.
    pub is_landing: Box<dyn Fn() -> bool>,
}

/// One pane while it is on the page.
pub struct TerminalRefit<Pane> {
    itself: Weak<Self>,
    pane: Pane,
    window: RefitWindow,
    options: RefitOptions,
    /// The newest one.
    terminal: Rc<RefCell<RefitTerminal>>,
    refit: Cell<Option<TimerId>>,
    settle: Cell<Option<TimerId>>,
}

impl<Pane> TerminalRefit<Pane> {
    fn clear(&self, timer: &Cell<Option<TimerId>>) {
        if let Some(timer) = timer.take() {
            self.window.timers.clear_timeout(timer);
        }
    }
}

impl<Pane> Drop for TerminalRefit<Pane> {
    fn drop(&mut self) {
        self.clear(&self.refit);
        self.clear(&self.settle);
    }
}

impl<Pane: SizedElement> TerminalRefit<Pane> {
    pub fn new(
        pane: Pane,
        window: RefitWindow,
        options: RefitOptions,
        terminal: Rc<RefCell<RefitTerminal>>,
    ) -> Rc<Self> {
        Rc::new_cyclic(|itself| Self {
            itself: Weak::clone(itself),
            pane,
            window,
            options,
            terminal,
            refit: Cell::default(),
            settle: Cell::default(),
        })
    }

    fn terminal(&self) -> RefitTerminal {
        self.terminal.borrow().clone()
    }

    /// Runs `run` later in place of what `timer` waits for.
    fn later(
        &self,
        timer: &Cell<Option<TimerId>>,
        delay_ms: f64,
        run: impl FnOnce(&Self) + 'static,
    ) {
        self.clear(timer);
        let pane = Weak::clone(&self.itself);
        let run = move || {
            if let Some(pane) = pane.upgrade() {
                run(&pane);
            }
        };
        timer.set(Some(
            self.window.timers.set_timeout(delay_ms, Box::new(run)),
        ));
    }

    fn schedule(&self, delay_ms: f64, by_observer: bool) {
        if !self.terminal().is_initialized.get() {
            return;
        }
        self.later(&self.refit, delay_ms, move |pane| {
            pane.refit.take();
            let is_dragging = (pane.window.is_resize_in_progress)();
            if resolve_refit_timer_action(by_observer, is_dragging)
                == RefitTimerAction::WaitForGesture
            {
                pane.schedule(delay_ms, true);
            } else if !pane.pane.has_room() {
                // A pane that is folded away keeps its terminal's size.
            } else if by_observer {
                // The pane has just been still for as long as the original then waits once more.
                pane.fit_and_flush();
            } else {
                (pane.terminal().fit)();
            }
        });
    }

    fn fit_and_flush(&self) {
        let terminal = self.terminal();
        (terminal.fit)();
        (terminal.flush_resize)();
    }

    /// The pane has another size.
    pub fn pane_resized(&self) {
        if (self.window.is_landing)() {
            self.clear(&self.refit);
            if self.terminal().is_initialized.get() && self.pane.has_room() {
                self.fit_and_flush();
            }
            return;
        }
        let is_dragging = (self.window.is_resize_in_progress)();
        if should_observer_schedule_refit(self.options.defer_container_resize, is_dragging) {
            self.schedule(OBSERVER_REFIT_DEBOUNCE_MS, true);
        }
    }

    /// The page told every terminal to take its pane's size: `terminal-panel-resize`.
    pub fn panel_resized(&self) {
        let RefitOptions {
            defer_container_resize,
            immediate_panel_resize,
            ..
        } = self.options;
        let is_landing = (self.window.is_landing)();
        let action =
            resolve_panel_resize_action(defer_container_resize, immediate_panel_resize, is_landing);
        let PanelResizeAction::DebouncedFit {
            delay_ms,
            schedule_settle_cleanup,
        } = action
        else {
            self.clear(&self.refit);
            // As in the original, whether the pane has any room is not asked here.
            if self.terminal().is_initialized.get() {
                self.fit_and_flush();
            }
            return;
        };
        self.schedule(delay_ms, false);
        if schedule_settle_cleanup {
            self.later(&self.settle, DEFERRED_RESIZE_SETTLE_MS, |pane| {
                pane.settle.take();
                let terminal = pane.terminal();
                if let Some(settled) = terminal.on_deferred_resize_settled
                    && terminal.is_initialized.get()
                {
                    settled();
                }
            });
        }
    }

    /// Follows the pane's size until what comes back is dropped.
    pub fn watch(self: &Rc<Self>) -> Subscription {
        let pane = Rc::downgrade(self);
        self.pane.on_resize(Box::new(move |_| {
            if let Some(pane) = pane.upgrade() {
                pane.pane_resized();
            }
        }))
    }
}

/// `element` is the pane, `None` until it is on the page.
pub fn use_terminal_refit(
    element: Option<HtmlElement>,
    options: RefitOptions,
    terminal: RefitTerminal,
) {
    let page = use_terminal_page();
    let newest = use_hook(|| Rc::new(RefCell::new(terminal.clone())));
    newest.replace(terminal);
    use_effect_with((element, options), move |(element, options)| {
        let element = element.clone().filter(|_| options.enabled)?;
        let (gate, layouts) = (page.resize_gate.clone(), Rc::clone(&page.layouts));
        let of_page = PageElement(element.clone().into());
        let window = RefitWindow {
            timers: Rc::clone(&page.timers),
            is_resize_in_progress: Box::new(move || gate.is_in_progress()),
            is_landing: Box::new(move || layouts.is_landing_for(Some(&of_page))),
        };
        let refit = TerminalRefit::new(element, window, *options, Rc::clone(&newest));
        let watch = refit.watch();
        let listener = page::window().map(|window| {
            let refit = Rc::clone(&refit);
            Listener::bubble(&window, "terminal-panel-resize", move |_| {
                refit.panel_resized()
            })
        });
        Some(Subscription::new(move || drop((watch, listener, refit))))
    });
}
