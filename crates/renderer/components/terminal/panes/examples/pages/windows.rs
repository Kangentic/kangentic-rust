//! The windows of the app, over the stores of the board's app. No task window is drawn here but the monitor's own.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_types::BoardConfigGetShortcutsResultItem;
use kangentic_ui_board::board_page::BoardPage;
use kangentic_ui_common::page;
use kangentic_ui_common::tab_focus::PageTimers;
use kangentic_ui_pop_out::app::Pushes;
use kangentic_ui_stores_board::{Shared, Subscription};
use kangentic_ui_utils_board::input::overlay_gate::OverlayGate;
use kangentic_ui_utils_board::page::Clock;
use kangentic_ui_utils_board::terminal::terminal_grid_registry::TerminalTrace;
use kangentic_ui_utils_text::terminal::terminal_layout_transition::TerminalLayouts;
use kangentic_ui_window_manager::terminal::browser::BrowserWindow;
use kangentic_ui_window_manager::terminal::manager_resize_gate::ManagerResizeGate;
use kangentic_ui_window_manager::terminal::resize_coalescer::WindowTerminalResizes;
use kangentic_ui_window_manager::{
    AppHost, BoardTaskDetail, ConversationInput, ConversationView, ManagedWindow,
    TaskWorkflowPanelInput, WindowViews, WindowsParts, use_windows_app_provider, window_managers,
};
use serde_json::Value;

use super::task_window::TaskWindow;

/// Its number, its channel and what hears it.
type Listener = (usize, &'static str, Rc<dyn Fn(Value)>);

/// What the main process says on its own.
#[derive(Clone, Default)]
pub struct Said {
    listeners: Rc<RefCell<Vec<Listener>>>,
    last: Rc<Cell<usize>>,
}

impl Said {
    pub fn say(&self, channel: &str, what: &Value) {
        let listeners = self.listeners.borrow().clone();
        for (_, heard, listener) in listeners {
            if heard == channel {
                listener(what.clone());
            }
        }
    }
}

impl Pushes for Said {
    fn hear(&self, channel: &'static str, listener: Box<dyn Fn(Value)>) -> Subscription {
        let number = self.last.get() + 1;
        self.last.set(number);
        self.listeners
            .borrow_mut()
            .push((number, channel, listener.into()));
        let listeners = Rc::clone(&self.listeners);
        Subscription::new(move || {
            listeners
                .borrow_mut()
                .retain(|(known, ..)| *known != number)
        })
    }
}

struct NoClock;

impl Clock for NoClock {
    fn now(&self) -> i64 {
        0
    }
}

/// The board has no windows here.
struct NoViews;

impl WindowViews for NoViews {
    fn use_conversation(&self, _: ConversationInput) -> ConversationView {
        ConversationView {
            has_response: false,
            task_id: None,
            task_title: String::new(),
            copied: false,
            copy_markdown: use_callback(|()| {}),
            jump_to_start: None,
            body: (|_| rsx! {}).into(),
        }
    }

    fn command_terminal(&self, _: Shared<ManagedWindow>, _: bool) -> Element {
        rsx! {}
    }

    fn task_detail(&self, of: BoardTaskDetail) -> Element {
        rsx! { TaskWindow { of } }
    }

    fn task_workflow_panel(&self, _: TaskWorkflowPanelInput) -> Element {
        rsx! {}
    }

    fn runnable_shortcuts(
        &self,
        shortcuts: &[BoardConfigGetShortcutsResultItem],
    ) -> Vec<BoardConfigGetShortcutsResultItem> {
        shortcuts.to_vec()
    }
}

/// Gives the windows to every component below, and what says the main process's news to them.
pub fn use_windows(page: &BoardPage) -> Said {
    let said = use_context_provider(Said::default);
    use_windows_app_provider(|| {
        let timers = Rc::new(PageTimers::default());
        let window = Rc::new(BrowserWindow);
        let trace = Rc::new(TerminalTrace::new(false, Rc::new(NoClock)));
        let gate = ManagerResizeGate::new(
            window.clone(),
            timers.clone(),
            window.clone(),
            trace.clone(),
        );
        let is_hidden = || page::document().is_some_and(|document| document.hidden());
        kangentic_ui_window_manager::WindowsApp::new(WindowsParts {
            layers: window_managers(),
            host: Rc::new(AppHost {
                core: page.core.clone(),
                window: page.window.clone(),
                board: page.board.clone(),
                sessions: page.sessions.clone(),
                replica: page.session_replica.clone(),
                configs: page.configs.clone(),
                projects: page.projects.clone(),
                toasts: page.toasts.clone(),
            }),
            views: Rc::new(NoViews),
            core: page.core.clone(),
            pushes: Rc::new(said.clone()),
            resizes: WindowTerminalResizes::new(gate, window.clone(), window.clone()),
            layouts: TerminalLayouts::new(timers.clone(), window, trace, Box::new(is_hidden)),
            timers,
            closing: Rc::default(),
            overlays: OverlayGate::default(),
            board: page.board.store().clone(),
            sessions: page.sessions.store().clone(),
            configs: page.configs.store().clone(),
            projects: page.projects.store().clone(),
            pop_outs: page.pop_outs.store().clone(),
        })
    });
    said
}
