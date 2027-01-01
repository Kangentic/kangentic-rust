//! The app around the Command Terminal: real stores, and everything a component below asks for.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use jiff::tz::TimeZone;
use kangentic_i18n::Locale;
use kangentic_shared_types::{BoardConfigGetShortcutsResultItem, GitResolveRefResultOkKind};
use kangentic_ui_command_bar::command_terminal_page::{
    CommandTerminalPage, command_terminal_memory, use_command_terminal_page_provider,
};
use kangentic_ui_command_bar::command_terminal_shortcuts::runnable_shortcuts;
use kangentic_ui_command_bar::window::command_terminal_window::CommandTerminalWindow;
use kangentic_ui_common::outside::{Outside, use_outside_provider};
use kangentic_ui_common::page;
use kangentic_ui_common::tab_focus::PageTimers;
use kangentic_ui_dialogs::app::{DialogPieces, Pieces, SelectField};
use kangentic_ui_hooks::agents::use_agent_drive_veil::AgentDriveVeilPage;
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_hooks::git::use_base_ref_kind::BaseRefs;
use kangentic_ui_hooks::git::use_branch_settings::BranchSettingsPage;
use kangentic_ui_hooks::input::BrowserInput;
use kangentic_ui_hooks::input::use_keybinding::Shortcuts;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{GIT_BRANCH, GIT_COMMIT_HORIZONTAL, MILESTONE};
use kangentic_ui_kit::link::use_core_provider;
use kangentic_ui_pop_out::app::use_pop_out_app_provider;
use kangentic_ui_stores_board::{Shared, Store};
use kangentic_ui_utils_board::git_branches::GitBranches;
use kangentic_ui_utils_board::terminal::terminal_grid_registry::TerminalTrace;
use kangentic_ui_utils_text::projects::project_probe::ProjectProbes;
use kangentic_ui_utils_text::terminal::terminal_find_registry::TerminalFindRegistry;
use kangentic_ui_utils_text::terminal::terminal_init_queue::TerminalInitQueue;
use kangentic_ui_utils_text::terminal::terminal_layout_transition::TerminalLayouts;
use kangentic_ui_window_manager::terminal::browser::BrowserWindow;
use kangentic_ui_window_manager::terminal::manager_resize_gate::ManagerResizeGate;
use kangentic_ui_window_manager::terminal::resize_coalescer::WindowTerminalResizes;
use kangentic_ui_window_manager::{
    ConversationInput, ConversationView, ManagedWindow, TaskWorkflowPanelInput, WindowManagers,
    WindowViews, use_windows_app_provider,
};
use serde_json::json;

use crate::board;
use crate::main_process::{MainProcess, NOW};
use crate::outside::Example;
use crate::pop_outs::pop_out_app;
use crate::shared::others::StandIns;
use crate::shared::{Ground, fake_page};

/// What a walk changes while it plays.
#[derive(Clone)]
pub struct App {
    pub main: Rc<MainProcess>,
    pub page: CommandTerminalPage,
    /// The buttons of a header that go into its menu.
    pub overflow: Rc<RefCell<Vec<String>>>,
}

struct Views;

impl WindowViews for Views {
    fn use_conversation(&self, _: ConversationInput) -> ConversationView {
        panic!("there is no conversation here")
    }

    fn command_terminal(
        &self,
        managed_window: Shared<ManagedWindow>,
        is_maximized: bool,
    ) -> Element {
        rsx! {
            CommandTerminalWindow { managed_window, is_maximized }
        }
    }

    fn task_workflow_panel(&self, _: TaskWorkflowPanelInput) -> Element {
        panic!("there is no task here")
    }

    fn runnable_shortcuts(
        &self,
        shortcuts: &[BoardConfigGetShortcutsResultItem],
    ) -> Vec<BoardConfigGetShortcutsResultItem> {
        runnable_shortcuts(shortcuts)
    }
}

struct FieldPieces;

impl Pieces for FieldPieces {
    fn base_kind_icon(
        &self,
        kind: GitResolveRefResultOkKind,
        size: f64,
        shows_branch: bool,
    ) -> Element {
        let icon = match kind {
            GitResolveRefResultOkKind::Tag => MILESTONE,
            GitResolveRefResultOkKind::Commit => GIT_COMMIT_HORIZONTAL,
            GitResolveRefResultOkKind::Branch if shows_branch => GIT_BRANCH,
            GitResolveRefResultOkKind::Branch => return VNode::empty(),
        };
        rsx! {
            Icon { icon, size, class: "shrink-0" }
        }
    }

    fn select(&self, _: SelectField) -> Element {
        panic!("there is no dropdown here")
    }

    fn reported_error(&self, _: &str, _: &'static str) -> Element {
        panic!("no field here shows a failure")
    }
}

fn app(main: &Rc<MainProcess>) -> App {
    let timers = Rc::new(PageTimers::default());
    let window = Rc::new(BrowserWindow);
    let trace = Rc::new(TerminalTrace::new(false, Rc::clone(main) as _));
    let gate = ManagerResizeGate::new(
        Rc::clone(&window) as _,
        Rc::clone(&timers) as _,
        Rc::clone(&window) as _,
        Rc::clone(&trace),
    );
    let is_hidden = || page::document().is_some_and(|document| document.hidden());
    let find_bars = TerminalFindRegistry::default();
    let focus = Rc::clone(main);
    let others = StandIns::new(
        Rc::clone(main) as _,
        find_bars.clone(),
        Rc::new(move |session_id, element| focus.may_focus(session_id, element)),
    );
    let overflow = Rc::clone(&others.overflow);
    let page = fake_page(Ground {
        outside: Rc::clone(main) as _,
        pushes: Rc::clone(main) as _,
        resizes: WindowTerminalResizes::new(gate, Rc::clone(&window) as _, Rc::clone(&window) as _),
        layouts: TerminalLayouts::new(Rc::clone(&timers) as _, window, trace, Box::new(is_hidden)),
        timers,
        layers: WindowManagers::default(),
        views: Rc::new(Views),
        // As in the original, it outlives a walk.
        memory: command_terminal_memory(),
        others: Rc::new(others),
        find_bars,
    });
    main.page.replace(Some(page.clone()));
    App {
        main: Rc::clone(main),
        page,
        overflow,
    }
}

/// Gives a component below everything it needs of the app. `fills` puts the data in before the first drawing.
pub fn use_app(main: &Rc<MainProcess>, fills: impl FnOnce(App)) {
    let time = LocalTime {
        #[expect(clippy::cast_precision_loss, reason = "a time in milliseconds")]
        now: NOW as f64,
        zone: TimeZone::UTC,
        locale: Locale::En,
    };
    // The prompts of a terminal's menu are the board's.
    board::use_app(&json!({}), Some(time));
    let app = use_hook(|| {
        let app = app(main);
        fills(app.clone());
        app
    });
    let page = use_command_terminal_page_provider(|| app.page.clone());
    use_windows_app_provider(|| page.windows.clone());
    use_core_provider(|| page.windows.core.clone());
    use_context_provider(|| Shortcuts {
        config: page.configs.store().clone(),
        rebind: Rc::default(),
        page: Rc::new(BrowserInput),
        is_mac: false,
    });
    use_context_provider(|| page.pages.clone());
    use_pop_out_app_provider(|| pop_out_app(&page));
    use_outside_provider(|| {
        Rc::new(Example {
            gate: page.windows.overlays.clone(),
            ..Example::default()
        }) as Rc<dyn Outside>
    });
    let base_refs = use_context_provider(|| BaseRefs::new(Rc::clone(main) as _));
    use_context_provider(|| BranchSettingsPage {
        window: Rc::clone(main) as _,
        branches: Rc::new(GitBranches::new(
            Rc::clone(main) as _,
            Rc::clone(main) as _,
            Rc::clone(main) as _,
        )),
        probes: ProjectProbes::new(
            Rc::clone(main) as _,
            Rc::clone(main) as _,
            Rc::clone(main) as _,
        ),
        base_refs,
    });
    use_context_provider(|| DialogPieces(Rc::new(FieldPieces)));
    use_context_provider(|| AgentDriveVeilPage {
        timers: Rc::new(PageTimers::default()),
        sessions: page.sessions.store().clone(),
        drives: Store::default(),
    });
    use_context_provider(|| {
        TerminalInitQueue::new(
            Rc::new(PageTimers::default()),
            Rc::new(BrowserWindow),
            Rc::default(),
            Box::new(|| false),
        )
    });
}
