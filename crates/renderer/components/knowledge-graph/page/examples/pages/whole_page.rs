//! The graph's page over the board, with what it needs of the app around it. The window of a conversation has the real
//! one, which waits for good where a walk gives no answer for it.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_types::BoardConfigGetShortcutsResultItem;
use kangentic_ui_common::overlays::portal::Draw;
use kangentic_ui_common::page;
use kangentic_ui_common::tab_focus::PageTimers;
use kangentic_ui_conversation::conversation::conversation_body::ConversationBody;
use kangentic_ui_conversation::conversation::use_conversation_state::{
    ConversationStateOptions, use_conversation_state,
};
use kangentic_ui_hooks::input::BrowserInput;
use kangentic_ui_hooks::input::use_keybinding::Shortcuts;
use kangentic_ui_hooks::projects::use_cross_project_page::AppPages;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_knowledge_graph::knowledge_graph_page::KnowledgeGraphPage;
use kangentic_ui_pop_out::app::{PopOutApp, PopOutParts, use_pop_out_app_provider};
use kangentic_ui_stores::{Shared, Store};
use kangentic_ui_utils_board::input::overlay_gate::OverlayGate;
use kangentic_ui_utils_board::terminal::terminal_grid_registry::TerminalTrace;
use kangentic_ui_utils_text::terminal::terminal_layout_transition::TerminalLayouts;
use kangentic_ui_window_manager::terminal::browser::BrowserWindow;
use kangentic_ui_window_manager::terminal::manager_resize_gate::ManagerResizeGate;
use kangentic_ui_window_manager::terminal::resize_coalescer::WindowTerminalResizes;
use kangentic_ui_window_manager::{
    AppHost, BoardTaskDetail, ConversationBodyLook, ConversationInput, ConversationView,
    ManagedWindow, TaskWorkflowPanelInput, WindowViews, WindowsApp, WindowsParts,
    use_windows_app_provider, window_managers,
};

use crate::quiet_app::{QuietApp, StoppedClock};
use crate::window_app;

struct Views;

impl WindowViews for Views {
    fn use_conversation(&self, of: ConversationInput) -> ConversationView {
        let (scrolled, anchored) = (of.on_scroll_consumed, of.on_tui_anchor_consumed);
        let state = use_conversation_state(ConversationStateOptions {
            project_id: of.project_id,
            anchor_session_id: of.anchor_session_id,
            request_key: of.request_key,
            tab_request: of.tab_request.map(Shared::new),
            scroll_target: of.scroll_target,
            on_scroll_consumed: Some(Rc::new(move || scrolled.call(()))),
            tui_anchor: of.tui_anchor,
            on_tui_anchor_consumed: Some(Rc::new(move || anchored.call(()))),
            is_task_live: Some(of.is_task_live),
        });
        let copied = state.clone();
        let copy_markdown = use_callback(move |()| copied.copy_markdown());
        let pager = state.paging.pager.clone();
        let jump_to_start = use_callback(move |()| pager.jump_to_start());
        let title = state
            .response
            .as_ref()
            .map(|response| response.about.task_title.clone());
        ConversationView {
            has_response: state.response.is_some(),
            task_id: state.task_id.clone(),
            task_title: title.unwrap_or_default(),
            copied: state.copied,
            copy_markdown,
            jump_to_start: state.paging.enabled.then_some(jump_to_start),
            body: Draw::from(move |look: ConversationBodyLook| {
                rsx! {
                    ConversationBody {
                        state: state.clone(),
                        is_focused: look.is_focused,
                        auto_follow_new_messages: look.auto_follow_new_messages,
                    }
                }
            }),
        }
    }

    fn command_terminal(&self, _: Shared<ManagedWindow>, _: bool) -> Element {
        rsx! {}
    }

    fn task_detail(&self, _: BoardTaskDetail) -> Element {
        rsx! {}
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

/// The app of a window of its own, whose core notes what it is asked.
fn pop_out_app(quiet: &QuietApp) -> PopOutApp {
    let still = window_app::quiet_app();
    PopOutApp::new(PopOutParts {
        core: quiet.core.clone(),
        sessions: quiet.app.sessions.clone(),
        board: still.board.clone(),
        stores: still.stores.clone(),
        windows: still.windows.clone(),
        screens: still.screens.clone(),
        pushes: still.pushes.clone(),
        page: still.page.clone(),
        focused_terminals: still.focused_terminals.clone(),
        webgl: still.webgl.clone(),
        is_mac: still.is_mac,
    })
}

fn windows_app(quiet: &QuietApp, around: &PopOutApp) -> WindowsApp {
    let app = &quiet.app;
    let timers = Rc::new(PageTimers::default());
    let window = Rc::new(BrowserWindow);
    let trace = Rc::new(TerminalTrace::new(false, Rc::new(StoppedClock)));
    let gate = ManagerResizeGate::new(
        Rc::clone(&window) as _,
        Rc::clone(&timers) as _,
        Rc::clone(&window) as _,
        Rc::clone(&trace),
    );
    let is_hidden = || page::document().is_some_and(|document| document.hidden());
    WindowsApp::new(WindowsParts {
        layers: window_managers(),
        host: Rc::new(AppHost {
            core: quiet.core.clone(),
            window: quiet.window.clone(),
            board: around.board.clone(),
            sessions: app.sessions.clone(),
            replica: app.replica.clone(),
            configs: app.configs.clone(),
            projects: app.projects.clone(),
            toasts: app.toasts.clone(),
        }),
        views: Rc::new(Views),
        core: quiet.core.clone(),
        pushes: around.pushes.clone(),
        resizes: WindowTerminalResizes::new(gate, Rc::clone(&window) as _, Rc::clone(&window) as _),
        layouts: TerminalLayouts::new(Rc::clone(&timers) as _, window, trace, Box::new(is_hidden)),
        timers,
        closing: Rc::default(),
        overlays: OverlayGate::default(),
        board: around.board.store().clone(),
        sessions: app.sessions.store().clone(),
        configs: app.configs.store().clone(),
        projects: app.projects.store().clone(),
        pop_outs: Store::default(),
    })
}

/// The app draws the page while the graph is open. The windows are inside what is compared.
#[component]
pub fn ShownPage(quiet: QuietApp) -> Element {
    let around = use_pop_out_app_provider(|| pop_out_app(&quiet));
    let windows = use_windows_app_provider(|| windows_app(&quiet, &around));
    use_context_provider(|| Shortcuts {
        config: windows.configs.clone(),
        rebind: Rc::default(),
        page: Rc::new(BrowserInput),
        is_mac: false,
    });
    use_context_provider(|| AppPages {
        usage: Store::default(),
        monitor: Store::default(),
        knowledge_graph: quiet.app.graph.store().clone(),
        workflows: Store::default(),
        announcements: Store::default(),
        updater: Store::default(),
        pop_outs: windows.pop_outs.clone(),
        close: Rc::new(|_| {}),
    });
    let is_open = use_store(quiet.app.graph.store(), |state| state.graph_open);
    rsx! {
        div { id: "knowledge-graph-detail-layer-root" }
        if is_open {
            KnowledgeGraphPage {}
        }
    }
}
