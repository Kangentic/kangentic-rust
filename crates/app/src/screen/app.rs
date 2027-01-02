//! The app of the page: every store and every part of it made once, and given to every screen.
//!
//! The app is in a `GlobalSignal`, because a live edit of any screen makes the root again: its context and hooks are
//! new, and the lists the stores hold have to stay.
//!
//! The parts need each other. So each gets [`Links`], which finds the app once all of it is there. `views.rs`,
//! `layout.rs` and the others beside them have one trait of a crate each, implemented for it.

use std::cell::{Cell, OnceCell};
use std::future::ready;
use std::ops::Deref;
use std::rc::Rc;

use dioxus::core::Runtime;
use dioxus::prelude::*;
use futures_util::FutureExt as _;
use kangentic_devtools_screens::app::DevtoolsApp;
use kangentic_devtools_screens::renderer::install::PageTerminals;
use kangentic_devtools_screens::renderer::state_mirror::PreviewStores;
use kangentic_devtools_screens::renderer::web::WebPage;
use kangentic_i18n::set_language;
use kangentic_ui_app::app_window::{AppStores, AppWindowParts, BrowserStorePage};
use kangentic_ui_app::browser_page::{BrowserPage, PageWork, ScreenWork, deep_stack};
use kangentic_ui_app::error_reporting::ErrorReporting;
use kangentic_ui_app::frame::use_frame_provider;
use kangentic_ui_app::hooks::use_project_switch_effect::ShownProject;
use kangentic_ui_app::index::{
    BrowserIndexPage, WindowParts, start_window, use_main_window_provider,
};
use kangentic_ui_app::main_window::BrowserMainPage;
use kangentic_ui_app::session_line::HostLine;
use kangentic_ui_app::terminal_page::{
    AgentInterrupts, PageClipboard, SavedPlaces, use_terminal_page_provider,
};
use kangentic_ui_app::{Frame, MainWindow, MainWindowParts, TerminalPage, TerminalPageParts};
use kangentic_ui_artifacts::app::{ArtifactsApp, ArtifactsParts, use_artifacts_app_provider};
use kangentic_ui_artifacts::artifacts::artifacts_first_save::BrowserTypingPage;
use kangentic_ui_artifacts::artifacts::view::notes::artifact_notes_model::read_notes_draft;
use kangentic_ui_backlog::connect::linear::LinearScreens;
use kangentic_ui_backlog::stores::BacklogStores;
use kangentic_ui_board::board_page::{BoardPage, BoardParts, use_board_page_provider};
use kangentic_ui_browser::app::{BrowserApp, use_browser_app_provider};
use kangentic_ui_changes::app::{ChangesApp, use_changes_app_provider};
use kangentic_ui_changes_list::outside::use_outside_provider as use_changes_list_outside_provider;
use kangentic_ui_command_bar::command_terminal_page::{
    CommandTerminalPage, CommandTerminalParts, command_terminal_memory,
    use_command_terminal_page_provider,
};
use kangentic_ui_common::faults::provide_faults;
use kangentic_ui_common::outside::use_outside_provider;
use kangentic_ui_common::tab_focus::PageTimers;
use kangentic_ui_common::window_wide;
use kangentic_ui_conversation::app::{LayoutApp, LayoutParts, use_layout_app_provider};
use kangentic_ui_dialogs::app::{DialogPieces, DialogsApp, DialogsParts, use_dialogs_app_provider};
use kangentic_ui_hooks::agents::use_agent_drive_veil::AgentDriveVeilPage;
use kangentic_ui_hooks::dictation::use_dictation::DictationActions;
use kangentic_ui_hooks::git::use_base_ref_kind::BaseRefs;
use kangentic_ui_hooks::git::use_branch_settings::BranchSettingsPage;
use kangentic_ui_hooks::git::use_git_work_state::GitWorkStates;
use kangentic_ui_hooks::input::BrowserInput;
use kangentic_ui_hooks::input::use_command_bar::CommandBarPage;
use kangentic_ui_hooks::input::use_cycle_shortcuts::{BrowserTerminalFocus, CyclePage};
use kangentic_ui_hooks::input::use_keybinding::Shortcuts;
use kangentic_ui_hooks::knowledge_graph_support::Computer;
use kangentic_ui_hooks::projects::sidebar_app::{
    SidebarApp, SidebarParts, use_sidebar_app_provider,
};
use kangentic_ui_hooks::projects::use_add_project::AddProject;
use kangentic_ui_hooks::session_update_coalescer::SessionUpdates;
use kangentic_ui_hooks::terminal::use_focused_sessions_sync::FocusedSessionsPage;
use kangentic_ui_hooks::terminal::use_mobile_terminal_streams_sync::MobileStreamsPage;
use kangentic_ui_hooks::terminal::use_terminal_resize::TerminalPanelPage;
use kangentic_ui_hooks::use_device_pixel_ratio::DevicePixelRatio;
use kangentic_ui_hooks::use_leftover_recheck::LeftoverRecheckPage;
use kangentic_ui_hooks::use_link_opener;
use kangentic_ui_hooks::window::HooksWindow as _;
use kangentic_ui_kit::drag::provide_drag_help;
use kangentic_ui_kit::link::{Core, CoreLink, use_core_provider};
use kangentic_ui_knowledge_graph::app::{
    KnowledgeGraphApp, KnowledgeGraphParts, use_knowledge_graph_app_provider,
};
use kangentic_ui_pop_out::app::{PopOutApp, PopOutParts, use_pop_out_app_provider, window_closing};
use kangentic_ui_pop_out::page::{self as pop_out_page, PopOutPage};
use kangentic_ui_settings_panel::app::{
    StatsAccountsApp, StatsAccountsParts, use_stats_accounts_app_provider,
};
use kangentic_ui_settings_tabs::app::{
    SettingsTabsApp, SettingsTabsParts, use_settings_tabs_app_provider,
};
use kangentic_ui_stores_board::screen::{BOARD, SESSIONS, Screens, show_store};
use kangentic_ui_task_detail::app::{
    BrowserPage as TaskPage, TaskDetailApp, TaskDetailParts, use_task_detail_app_provider,
};
use kangentic_ui_task_detail::linear::linear_setup_dialog::LinearSetupDialog;
use kangentic_ui_task_detail::linear::linear_team_picker::LinearTeamPicker;
use kangentic_ui_terminal::terminals_page::{
    TerminalsPage, TerminalsParts, use_terminals_page_provider,
};
use kangentic_ui_utils_board::browser::browser_navigation_registry::BrowserNavigationTargets;
use kangentic_ui_utils_board::git_branches::GitBranches;
use kangentic_ui_utils_board::input::escape_ownership::escape_owned_elsewhere;
use kangentic_ui_utils_board::input::keybindings::is_mac_platform;
use kangentic_ui_utils_board::input::overlay_gate::OverlayGate;
use kangentic_ui_utils_board::page::Spawn;
use kangentic_ui_utils_board::renderer_failure::RendererFailures;
use kangentic_ui_utils_board::terminal::focused_terminals::FocusedTerminals;
use kangentic_ui_utils_board::terminal::terminal_anchor_registry::TerminalAnchors;
use kangentic_ui_utils_board::terminal::terminal_arrival_focus::ArrivalFocus;
use kangentic_ui_utils_board::terminal::terminal_grid_registry::{TerminalGrids, TerminalTrace};
use kangentic_ui_utils_text::input::page_back_registry::PageBacks;
use kangentic_ui_utils_text::look::icon_registry::IconRegistry;
use kangentic_ui_utils_text::minute_clock::MinuteClock;
use kangentic_ui_utils_text::page::{TimerId, Timers};
use kangentic_ui_utils_text::projects::project_probe::ProjectProbes;
use kangentic_ui_utils_text::terminal::parked_terminals::ParkedTerminals;
use kangentic_ui_utils_text::terminal::scroll_latency_probe::ScrollLatencyProbe;
use kangentic_ui_utils_text::terminal::terminal_find_registry::TerminalFindRegistry;
use kangentic_ui_utils_text::terminal::terminal_init_queue::TerminalInitQueue;
use kangentic_ui_utils_text::terminal::terminal_layout_transition::TerminalLayouts;
use kangentic_ui_utils_text::terminal::terminal_mount_registry::MountedTerminals;
use kangentic_ui_utils_text::terminal::terminal_webgl::WebglAttachments;
use kangentic_ui_window_manager::app::AppHost;
use kangentic_ui_window_manager::terminal::browser::BrowserWindow;
use kangentic_ui_window_manager::terminal::manager_resize_gate::ManagerResizeGate;
use kangentic_ui_window_manager::terminal::resize_coalescer::WindowTerminalResizes;
use kangentic_ui_window_manager::{
    WindowsApp, WindowsParts, use_windows_app_provider, window_managers,
};
use kangentic_ui_workflows::app::{WorkflowsApp, WorkflowsParts, use_workflows_app_provider};
use kangentic_ui_workflows::workflow_origin::current_workflow_origin;
use kangentic_window_api::local_fonts::LocalFontList;
use kangentic_window_api::messages::sessions::SetMounted;
use kangentic_window_api::web_fonts::WebFonts;
use kangentic_window_api::window_start::WindowStart;
use wasm_bindgen::JsCast as _;

use super::between::around::PageAround;
use super::between::artifacts::{PageStorage, follow_imports};
use super::between::browser::{browser_app, links_of_tasks};
use super::between::changes::changes_app;
use super::between::dictation::provide_dictation;
use super::between::line::{InView, ShownSessions};
use super::between::outside::{Catalog, show_shared_stores};
use super::between::pieces::AppPieces;
use super::between::pop_out::{follow_knowledge_graph, show_stores};
use super::desktop::file_paths::path_for_file;
use super::desktop::focus_mark::mark_focus_by_key;
use super::desktop::held_button::keep_held_button;
use super::desktop::installed_fonts::use_installed_fonts;
use super::desktop::keyboard_menu::aim_keyboard_menu;
use super::desktop::page_clipboard::use_window_clipboard;
use super::desktop::page_motion::keep_moving;
use super::desktop::side_buttons::give_side_buttons;
use super::desktop::system_menu::open_system_menu;
use super::desktop::title_bar_drag::drag_by_title_bar;
use super::developer::{dev_build, provide_devtools};
use super::heard::CorePushes;
use super::keyboard::{FocusWay, Help};
use super::place_again::keep_place;
use super::reload::reload_lists;
use super::reports::{faults_of_parts, page_reporting};
use crate::dev::IS_DEV;
use crate::window_arguments::{self, page_number, window_arguments};

static APP: GlobalSignal<Option<App>> = Signal::global(|| None);

/// Everything of the page. A clone is the same one.
#[derive(Clone)]
pub struct App(Rc<AppParts>);

pub struct AppParts {
    pub core: Core,
    pub stores: AppStores,
    pub windows: WindowsApp,
    pub main: MainWindow,
    pub frame: Frame,
    pub terminals: TerminalPage,
    pub browser: BrowserApp,
    pub command: CommandTerminalPage,
    pub around: Rc<PageAround>,
    pub board: BoardPage,
    pub artifacts: ArtifactsApp,
    pub changes: ChangesApp,
    pub detail: TaskDetailApp,
    pub pop_out: PopOutApp,
    pub branches: BranchSettingsPage,
    pub task_links: use_link_opener::Links,
    pub targets: BrowserNavigationTargets,
    pub dictation: DictationActions<BrowserPage>,
    pub workflows: WorkflowsApp,
    pub page_backs: Rc<PageBacks>,
    pub page: Rc<dyn PopOutPage>,
    pub reporting: ErrorReporting,
    links: Links,
    find_bars: TerminalFindRegistry,
    failures: Rc<RendererFailures>,
    git_work: GitWorkStates,
    inits: Rc<TerminalInitQueue>,
    pub(super) screens: OtherScreens,
}

impl Deref for App {
    type Target = AppParts;

    fn deref(&self) -> &AppParts {
        &self.0
    }
}

/// The way to the app for a part that is made before it.
#[derive(Clone, Default)]
pub struct Links(Rc<OnceCell<App>>);

impl Links {
    #[expect(
        clippy::expect_used,
        reason = "`the_app` sets it before anything is drawn or heard"
    )]
    pub fn app(&self) -> &App {
        self.0.get().expect("the app is not there yet")
    }
}

/// What this computer and this page are, and what every part shares.
struct Ground {
    core: Core,
    in_view: Rc<ShownSessions>,
    platform: &'static str,
    screens: Screens,
    spawn: Rc<dyn Spawn>,
    timers: Rc<dyn Timers>,
    trace: Rc<TerminalTrace>,
    failures: Rc<RendererFailures>,
    reporting: ErrorReporting,
    pushes: Rc<CorePushes>,
    page: Rc<dyn PopOutPage>,
    links: Links,
    find_bars: TerminalFindRegistry,
    targets: BrowserNavigationTargets,
    dictation: DictationActions<BrowserPage>,
    minutes: Rc<MinuteClock>,
    page_backs: Rc<PageBacks>,
}

impl Ground {
    fn new(core: Rc<dyn CoreLink>) -> Self {
        let screens = Screens::here();
        let timers: Rc<dyn Timers> = Rc::new(AppTimers {
            page: PageTimers::default(),
            screens: screens.clone(),
        });
        let in_view = Rc::<ShownSessions>::default();
        let arguments = window_arguments();
        let start = WindowStart::read_in(&arguments, IS_DEV);
        let page: Rc<dyn PopOutPage> = Rc::new(pop_out_page::BrowserPage::new(
            start,
            is_escape_owned_elsewhere,
        ));
        let core = Core::new(InView {
            core,
            shown: Rc::clone(&in_view),
            screens: screens.clone(),
        });
        Self {
            reporting: page_reporting(core.clone()),
            core,
            in_view,
            platform: platform(),
            spawn: Rc::new(ScreenWork(screens.clone())),
            screens,
            minutes: MinuteClock::new(Rc::new(BrowserPage), Rc::clone(&timers)),
            timers,
            trace: Rc::new(TerminalTrace::new(IS_DEV, Rc::new(BrowserPage))),
            failures: Rc::new(RendererFailures::new(deep_stack)),
            pushes: Rc::new(CorePushes::new(page_number(&arguments), Rc::clone(&page))),
            page,
            links: Links::default(),
            find_bars: TerminalFindRegistry::default(),
            targets: BrowserNavigationTargets::default(),
            dictation: DictationActions::default(),
            page_backs: Rc::default(),
        }
    }
}

/// The timers of the app. A timer rings in the component that set it, and what the app waits for, such as the save
/// of a layout, is often set by a window that closes. So each of these rings in the root, which stays.
struct AppTimers {
    page: PageTimers,
    screens: Screens,
}

impl Timers for AppTimers {
    fn now(&self) -> f64 {
        self.page.now()
    }

    fn set_timeout(&self, delay_ms: f64, run: Box<dyn FnOnce()>) -> TimerId {
        let _screens = self.screens.enter();
        Runtime::current().in_scope(ScopeId::ROOT, || self.page.set_timeout(delay_ms, run))
    }

    fn clear_timeout(&self, timer: TimerId) {
        self.page.clear_timeout(timer);
    }
}

/// `isMacPlatform` for the computer this page runs on.
pub(super) fn is_mac() -> bool {
    is_mac_platform(platform())
}

/// `platform` of the original. A window that was not told, such as one the test container opens, asks its browser.
fn platform() -> &'static str {
    match window_arguments::computer(&window_arguments()) {
        Some(("darwin", _)) => return "darwin",
        Some(("linux", _)) => return "linux",
        Some(_) => return "win32",
        None => {}
    }
    let agent = web_sys::window().and_then(|window| window.navigator().user_agent().ok());
    match agent {
        Some(agent) if agent.contains("Mac OS") => "darwin",
        Some(agent) if agent.contains("Linux") => "linux",
        _ => "win32",
    }
}

fn is_escape_owned_elsewhere(event: &web_sys::KeyboardEvent) -> bool {
    let target = event.target().and_then(|target| target.dyn_into().ok());
    let target = target.map(kangentic_ui_app::browser_page::BrowserElement);
    escape_owned_elsewhere(&BrowserPage, event.default_prevented(), target.as_ref())
}

fn prefers_dark() -> bool {
    let window = web_sys::window();
    let query = window.and_then(|window| window.match_media("(prefers-color-scheme: dark)").ok());
    query.flatten().is_some_and(|query| query.matches())
}

fn is_page_hidden() -> bool {
    let document = web_sys::window().and_then(|window| window.document());
    document.is_some_and(|document| document.hidden())
}

fn start_stores(ground: &Ground, arrival: &Rc<ArrivalFocus>) -> AppStores {
    let parts = AppWindowParts {
        spawn: Rc::clone(&ground.spawn),
        clock: Rc::new(BrowserPage),
        core: ground.core.clone(),
        pushes: Rc::clone(&ground.pushes) as _,
        timers: Rc::clone(&ground.timers),
        page: Rc::new(BrowserStorePage),
        pop_out: Rc::clone(&ground.page),
        failures: Rc::clone(&ground.failures),
        icons: IconRegistry::new(Rc::new(Catalog), Rc::clone(&ground.spawn)),
        arrival: Rc::clone(arrival),
        windows: window_managers(),
        read_notes_draft: Rc::new(read_notes_draft),
        current_workflow_origin: {
            let links = ground.links.clone();
            Rc::new(move |_| current_workflow_origin(&links.app().workflows))
        },
    };
    AppStores::start(parts, prefers_dark())
}

/// What holds the terminals still while a window changes its size. A page has one of each.
struct Held {
    gate: ManagerResizeGate,
    layouts: Rc<TerminalLayouts<kangentic_ui_window_manager::terminal::browser::PageElement>>,
    webgl: WebglAttachments,
}

impl Held {
    fn new(ground: &Ground) -> Self {
        let (timers, trace) = (|| Rc::clone(&ground.timers), || Rc::clone(&ground.trace));
        Self {
            gate: ManagerResizeGate::new(
                Rc::new(BrowserWindow),
                timers(),
                Rc::new(BrowserWindow),
                trace(),
            ),
            layouts: TerminalLayouts::new(
                timers(),
                Rc::new(BrowserWindow),
                trace(),
                Box::new(is_page_hidden),
            ),
            webgl: WebglAttachments::new(timers(), trace(), Rc::clone(&ground.failures)),
        }
    }
}

fn windows_of(ground: &Ground, stores: &AppStores, held: &Held) -> WindowsApp {
    let host = AppHost {
        core: ground.core.clone(),
        window: stores.window.clone(),
        board: stores.board.clone(),
        sessions: stores.sessions.clone(),
        replica: stores.replica.clone(),
        configs: stores.configs.clone(),
        projects: stores.projects.clone(),
        toasts: stores.toasts.clone(),
    };
    WindowsApp::new(WindowsParts {
        layers: stores.window.parts.windows.clone(),
        host: Rc::new(host),
        views: Rc::new(ground.links.clone()),
        core: ground.core.clone(),
        pushes: Rc::clone(&ground.pushes) as _,
        timers: Rc::clone(&ground.timers),
        closing: window_closing(),
        resizes: WindowTerminalResizes::new(
            held.gate.clone(),
            Rc::new(BrowserWindow),
            Rc::new(BrowserWindow),
        ),
        layouts: Rc::clone(&held.layouts),
        overlays: OverlayGate::default(),
        board: stores.board.store().clone(),
        sessions: stores.replica.store().clone(),
        configs: stores.configs.store().clone(),
        projects: stores.projects.store().clone(),
        pop_outs: stores.pop_outs.store().clone(),
    })
}

fn main_window(
    ground: &Ground,
    stores: &AppStores,
    windows: &WindowsApp,
    held: &Held,
) -> MainWindow {
    MainWindow::new(MainWindowParts {
        updates: SessionUpdates::new(
            Rc::new(stores.replica.clone()),
            Rc::clone(&ground.timers),
            Rc::new(BrowserWindow),
            Rc::new(BrowserPage),
        ),
        webgl: held.webgl.clone(),
        stores: stores.clone(),
        windows: windows.clone(),
        page: Rc::new(BrowserMainPage),
        outside: Rc::new(ground.links.clone()),
        shown_project: ShownProject::default(),
        is_ephemeral_preview: ground.page.window_start().is_ephemeral_preview,
    })
}

fn terminals_of(ground: &Ground, stores: &AppStores, frame: &Frame, held: Held) -> TerminalPage {
    let trace = || Rc::clone(&ground.trace);
    let line = HostLine::new(
        ground.core.clone(),
        Rc::clone(&ground.spawn),
        Rc::clone(&ground.timers),
    );
    ground.in_view.tell(&line);
    let tells = frame.clone();
    TerminalPage::new(TerminalPageParts {
        platform: ground.platform.to_owned(),
        is_dev: IS_DEV,
        line,
        clipboard: Rc::new(PageClipboard(frame.clone())),
        interrupts: Rc::new(AgentInterrupts {
            frame: frame.clone(),
            drives: stores.agent_drive.clone(),
        }),
        failures: Rc::clone(&ground.failures),
        faults: faults_of_parts(&ground.failures),
        trace: trace(),
        probe: ScrollLatencyProbe::new(IS_DEV, Rc::clone(&ground.timers), Rc::new(BrowserWindow)),
        spawn: Rc::clone(&ground.spawn),
        microtasks: Rc::new(BrowserWindow),
        webgl: held.webgl,
        parked: Rc::new(ParkedTerminals::new(trace())),
        focused: Rc::new(FocusedTerminals::new(trace())),
        mounted: MountedTerminals::new(Rc::new(BrowserWindow), move |session_ids: Vec<String>| {
            drop(tells.ask(SetMounted { session_ids }));
        }),
        captures: Rc::default(),
        grids: Rc::new(TerminalGrids::new(trace())),
        anchors: TerminalAnchors::default(),
        tip_slot: window_wide::tip_slot(),
        last_focused: Rc::default(),
        typing: Rc::default(),
        saved_places: SavedPlaces::default(),
        transient_terminals: Cell::default(),
        timers: Rc::clone(&ground.timers),
        layouts: held.layouts,
        resize_gate: held.gate,
        path_for_file: Box::new(path_for_file),
    })
}

/// The start of terminals waits for a drag on the board to end.
fn terminal_starts(
    ground: &Ground,
    main: &MainWindow,
    terminals: &TerminalPage,
) -> Rc<TerminalInitQueue> {
    let updates = main.updates.clone();
    let inits = TerminalInitQueue::new(
        Rc::clone(&ground.timers),
        Rc::new(BrowserWindow),
        Rc::clone(&terminals.typing),
        Box::new(move || updates.is_board_drag_active()),
    );
    let resumes = Rc::clone(&inits);
    // As long as the page.
    std::mem::forget(
        main.updates
            .on_board_drag_end(move || resumes.board_drag_ended()),
    );
    inits
}

fn board_of(ground: &Ground, stores: &AppStores, main: &MainWindow) -> BoardPage {
    BoardPage::new(BoardParts {
        core: ground.core.clone(),
        window: stores.window.clone(),
        board: stores.board.clone(),
        sessions: stores.sessions.clone(),
        session_replica: stores.replica.clone(),
        configs: stores.configs.clone(),
        projects: stores.projects.clone(),
        workflows: stores.workflows.clone(),
        workflows_page: stores.workflows_page.clone(),
        backlog: stores.backlog.clone(),
        ssh: stores.ssh_hosts.clone(),
        toasts: stores.toasts.clone(),
        pop_outs: stores.pop_outs.clone(),
        session_updates: main.updates.clone(),
        others: Rc::new(ground.links.clone()),
    })
}

fn command_terminal(
    ground: &Ground,
    stores: &AppStores,
    windows: &WindowsApp,
    main: &MainWindow,
) -> CommandTerminalPage {
    CommandTerminalPage::new(CommandTerminalParts {
        windows: windows.clone(),
        window: stores.window.clone(),
        sessions: stores.sessions.clone(),
        session_replica: stores.replica.clone(),
        configs: stores.configs.clone(),
        projects: stores.projects.clone(),
        toasts: stores.toasts.clone(),
        pages: main.pages(),
        failures: Rc::clone(&ground.failures),
        find_bars: ground.find_bars.clone(),
        others: Rc::new(ground.links.clone()),
        memory: command_terminal_memory(),
    })
}

fn artifacts_of(ground: &Ground, stores: &AppStores, terminals: &TerminalPage) -> ArtifactsApp {
    ArtifactsApp::new(ArtifactsParts {
        core: ground.core.clone(),
        configs: stores.configs.clone(),
        projects: stores.projects.clone(),
        sessions: stores.sessions.clone(),
        board: stores.board.store().clone(),
        replica: stores.replica.clone(),
        session_window: stores.window.clone(),
        local_artifacts: stores.local_artifacts.clone(),
        accounts: stores.accounts.store().clone(),
        toasts: stores.toasts.clone(),
        ids: stores.window.clone(),
        storage: Rc::new(PageStorage),
        pop_out: Rc::clone(&ground.page),
        typing_page: Rc::new(BrowserTypingPage),
        terminal_typing: Rc::clone(&terminals.typing),
        last_terminal: Rc::clone(&terminals.last_focused),
        navigation_targets: Rc::new(ground.targets.clone()),
        elsewhere: Rc::new(ground.links.clone()),
    })
}

fn computer(platform: &str) -> Computer {
    // The only thing that reads the second is whether local models run here, which needs `arm64` on a Mac.
    let arguments = window_arguments();
    let arch = match window_arguments::computer(&arguments) {
        Some((_, arch)) => arch,
        None if platform == "darwin" => "arm64",
        None => "x64",
    };
    Computer {
        platform: platform.to_owned(),
        arch: arch.to_owned(),
    }
}

fn task_detail(
    ground: &Ground,
    stores: &AppStores,
    main: &MainWindow,
    terminals: &TerminalPage,
    around: &Rc<PageAround>,
) -> TaskDetailApp {
    TaskDetailApp::new(TaskDetailParts {
        core: ground.core.clone(),
        window: around.clone(),
        board: stores.board.clone(),
        backlog: stores.backlog.clone(),
        sessions: stores.sessions.clone(),
        replica: stores.replica.clone(),
        configs: stores.configs.clone(),
        projects: stores.projects.store().clone(),
        pages: main.pages(),
        captures: Rc::clone(&terminals.captures),
        finds: ground.find_bars.clone(),
        timers: Rc::clone(&ground.timers),
        computer: computer(ground.platform),
        page: Rc::new(TaskPage),
        elsewhere: Rc::new(ground.links.clone()),
    })
}

fn system_windows(ground: &Ground, stores: &AppStores, terminals: &TerminalPage) -> PopOutApp {
    PopOutApp::new(PopOutParts {
        core: ground.core.clone(),
        sessions: stores.sessions.clone(),
        board: stores.board.clone(),
        stores: Rc::new(ground.links.clone()),
        windows: Rc::new(ground.links.clone()),
        screens: Rc::new(ground.links.clone()),
        pushes: Rc::clone(&ground.pushes) as _,
        page: Rc::clone(&ground.page),
        focused_terminals: Rc::clone(&terminals.focused),
        webgl: terminals.webgl.clone(),
        is_mac: is_mac(),
    })
}

fn branches_of(ground: &Ground, around: &Rc<PageAround>) -> BranchSettingsPage {
    let clock = Rc::new(BrowserPage);
    BranchSettingsPage {
        window: around.clone(),
        branches: Rc::new(GitBranches::new(
            around.clone(),
            clock.clone(),
            Rc::clone(&ground.spawn),
        )),
        probes: ProjectProbes::new(around.clone(), clock, Rc::clone(&ground.spawn)),
        base_refs: BaseRefs::new(around.clone()),
    }
}

/// The apps of the screens that nothing outside their crates reads.
pub(super) struct OtherScreens {
    terminals: TerminalsPage,
    layout: LayoutApp,
    sidebar: SidebarApp,
    dialogs: DialogsApp,
    stats: StatsAccountsApp,
    settings: SettingsTabsApp,
    /// None in a build for users.
    pub(super) devtools: Option<DevtoolsApp>,
    graph: KnowledgeGraphApp,
}

impl OtherScreens {
    fn new(
        ground: &Ground,
        stores: &AppStores,
        main: &MainWindow,
        board: &BoardPage,
        terminals: &TerminalPage,
        around: &Rc<PageAround>,
    ) -> Self {
        let links = || Rc::new(ground.links.clone());
        Self {
            terminals: TerminalsPage::new(TerminalsParts {
                board_page: board.clone(),
                accounts: stores.accounts.clone(),
                monitor: stores.monitor.clone(),
                reasons: Rc::clone(&stores.reasons),
                minutes: Rc::clone(&ground.minutes),
                platform: ground.platform,
                find_bars: ground.find_bars.clone(),
                terminals: links(),
            }),
            layout: layout_of(ground, stores),
            sidebar: SidebarApp::new(SidebarParts {
                board: stores.board.clone(),
                projects: stores.projects.clone(),
                configs: stores.configs.clone(),
                hosts: stores.ssh_hosts.clone(),
                toasts: stores.toasts.clone(),
                sessions: stores.replica.store().clone(),
                elsewhere: links(),
            }),
            dialogs: DialogsApp::new(DialogsParts {
                window: around.clone(),
                board: stores.board.clone(),
                configs: stores.configs.clone(),
                hosts: stores.ssh_hosts.clone(),
                projects: stores.projects.clone(),
                leftovers: stores.leftover_processes.clone(),
                sessions: stores.replica.store().clone(),
                workflows: stores.workflows.store().clone(),
                elsewhere: links(),
            }),
            stats: StatsAccountsApp::new(StatsAccountsParts {
                dashboard: stores.usage_dashboard.clone(),
                projects: stores.projects.clone(),
                sessions: stores.replica.store().clone(),
                configs: stores.configs.clone(),
                accounts: stores.accounts.clone(),
                toasts: stores.toasts.clone(),
                window: around.clone(),
                open: links(),
            }),
            settings: settings_of(ground, stores, main),
            devtools: IS_DEV.then(|| devtools_of(stores, terminals)),
            graph: graph_of(ground, stores, terminals),
        }
    }
}

fn layout_of(ground: &Ground, stores: &AppStores) -> LayoutApp {
    LayoutApp::new(LayoutParts {
        toasts: stores.toasts.clone(),
        configs: stores.configs.clone(),
        projects: stores.projects.clone(),
        board: stores.board.clone(),
        sessions: stores.sessions.clone(),
        workflows: stores.workflows.store().clone(),
        announcements: stores.announcements.clone(),
        updater: stores.updater.clone(),
        usage: stores.usage_dashboard.clone(),
        monitor: stores.monitor.clone(),
        knowledge_graph: stores.knowledge_graph.clone(),
        workflows_page: stores.workflows_page.clone(),
        clock: Rc::new(BrowserPage),
        is_mac: is_mac(),
        dev: dev_build(
            &ground.core,
            stores,
            &ground.timers,
            ground.page.window_start(),
        ),
        elsewhere: Rc::new(ground.links.clone()),
    })
}

fn settings_of(ground: &Ground, stores: &AppStores, main: &MainWindow) -> SettingsTabsApp {
    let sounds = main.clone();
    SettingsTabsApp::new(SettingsTabsParts {
        computer: computer(ground.platform),
        is_dev: IS_DEV,
        is_ephemeral_preview: ground.page.window_start().is_ephemeral_preview,
        preview_event_sound: Rc::new(move |event, sound| {
            sounds.sounds().preview_event_sound(event, sound)
        }),
        board: stores.board.clone(),
        dictation: stores.dictation.clone(),
        mobile: stores.mobile.clone(),
        ssh: stores.ssh_hosts.clone(),
        pushes: Rc::clone(&ground.pushes) as _,
        ids: stores.window.clone(),
        open: Rc::new(ground.links.clone()),
    })
}

fn graph_of(ground: &Ground, stores: &AppStores, terminals: &TerminalPage) -> KnowledgeGraphApp {
    KnowledgeGraphApp::new(KnowledgeGraphParts {
        graph: stores.knowledge_graph.clone(),
        configs: stores.configs.clone(),
        projects: stores.projects.clone(),
        sessions: stores.sessions.clone(),
        replica: stores.replica.clone(),
        toasts: stores.toasts.clone(),
        windows: stores.window.parts.windows.knowledge_graph.clone(),
        computer: computer(ground.platform),
        webgl: terminals.webgl.clone(),
    })
}

fn workflows_of(
    ground: &Ground,
    stores: &AppStores,
    windows: &WindowsApp,
    board: &BoardPage,
) -> WorkflowsApp {
    WorkflowsApp::new(WorkflowsParts {
        board: board.clone(),
        monitor: stores.monitor.clone(),
        updater: stores.updater.clone(),
        graph: stores.knowledge_graph.clone(),
        usage: stores.usage_dashboard.clone(),
        windows: windows.layers.workflows.clone(),
        overlays: windows.overlays.clone(),
        finds: ground.find_bars.clone(),
        page_backs: Rc::clone(&ground.page_backs),
        minutes: Rc::clone(&ground.minutes),
        reasons: Rc::clone(&stores.reasons),
        others: Rc::new(ground.links.clone()),
    })
}

fn devtools_of(stores: &AppStores, terminals: &TerminalPage) -> DevtoolsApp {
    let seen = PreviewStores {
        accounts: stores.accounts.store().clone(),
        agent_drive: stores.agent_drive.clone(),
        announcements: stores.announcements.store().clone(),
        backlog: stores.backlog.store().clone(),
        board: stores.board.store().clone(),
        config: stores.configs.store().clone(),
        dictation: stores.dictation.clone(),
        knowledge_graph: stores.knowledge_graph.store().clone(),
        leftover_processes: stores.leftover_processes.store().clone(),
        local_artifacts: stores.local_artifacts.store().clone(),
        mobile: stores.mobile.store().clone(),
        monitor: stores.monitor.store().clone(),
        pop_out: stores.pop_outs.store().clone(),
        pr_sign_in: stores.pr_sign_ins.store().clone(),
        project: stores.projects.store().clone(),
        session: stores.replica.store().clone(),
        ssh: stores.ssh_hosts.store().clone(),
        toast: stores.toasts.store().clone(),
        updater: stores.updater.store().clone(),
        usage_dashboard: stores.usage_dashboard.store().clone(),
        workflow: stores.workflows.store().clone(),
        workflows_page: stores.workflows_page.store().clone(),
    };
    let inspected = PageTerminals {
        grids: Rc::clone(&terminals.grids),
        trace: Rc::clone(&terminals.trace),
        webgl: terminals.webgl.clone(),
        probe: Rc::clone(&terminals.probe),
    };
    DevtoolsApp::new(seen, Rc::new(inspected), Rc::new(WebPage))
}

impl App {
    fn new(ground: &Ground) -> Self {
        let clock = Rc::new(BrowserPage);
        let arrival = Rc::new(ArrivalFocus::new(clock, Rc::clone(&ground.trace)));
        let stores = start_stores(ground, &arrival);
        let held = Held::new(ground);
        let windows = windows_of(ground, &stores, &held);
        let main = main_window(ground, &stores, &windows, &held);
        let frame = main.frame(Rc::new(BrowserMainPage), Rc::new(BrowserWindow));
        let terminals = terminals_of(ground, &stores, &frame, held);
        let command = command_terminal(ground, &stores, &windows, &main);
        let around = Rc::new(PageAround {
            stores: stores.clone(),
            windows: windows.clone(),
            frame: frame.clone(),
            arrival,
            platform: ground.platform,
            command: command.clone(),
            fonts: LocalFontList::new(WebFonts::default()),
        });
        let board = board_of(ground, &stores, &main);
        Self(Rc::new(AppParts {
            browser: browser_app(
                &stores,
                &windows,
                &terminals,
                ground.targets.clone(),
                ground.dictation.clone(),
                ground.platform,
            ),
            artifacts: artifacts_of(ground, &stores, &terminals),
            changes: changes_app(
                ground.core.clone(),
                stores.configs.clone(),
                &around,
                Rc::clone(&ground.failures),
                ground.reporting.clone(),
            ),
            detail: task_detail(ground, &stores, &main, &terminals, &around),
            pop_out: system_windows(ground, &stores, &terminals),
            branches: branches_of(ground, &around),
            task_links: links_of_tasks(ground.core.clone(), &stores, &command, is_mac()),
            targets: ground.targets.clone(),
            dictation: ground.dictation.clone(),
            workflows: workflows_of(ground, &stores, &windows, &board),
            page_backs: Rc::clone(&ground.page_backs),
            page: Rc::clone(&ground.page),
            reporting: ground.reporting.clone(),
            links: ground.links.clone(),
            find_bars: ground.find_bars.clone(),
            failures: Rc::clone(&ground.failures),
            git_work: GitWorkStates::new(around.clone(), Rc::clone(&ground.timers)),
            inits: terminal_starts(ground, &main, &terminals),
            screens: OtherScreens::new(ground, &stores, &main, &board, &terminals, &around),
            core: ground.core.clone(),
            stores,
            windows,
            main,
            frame,
            terminals,
            command,
            around,
            board,
        }))
    }
}

/// The app that is there, or a new one that follows the core for as long as the page lives.
pub fn the_app(connect: impl FnOnce() -> Rc<dyn CoreLink>) -> App {
    if let Some(app) = APP.peek().clone() {
        return app;
    }
    let ground = Ground::new(connect());
    let app = App::new(&ground);
    // Every answer it waits for is there at once, so the first drawing has the language.
    std::mem::forget(
        start_window(WindowParts {
            index: &BrowserIndexPage,
            page: Rc::clone(&ground.page),
            core: ground.core.clone(),
            spawn: Rc::new(PageWork),
            reporting: &ground.reporting,
            failures: &ground.failures,
            activate_locale: &|locale| {
                // Nothing is drawn yet. To draw all of it again from here would stop the page.
                set_language(locale);
                Box::pin(ready(Ok(())))
            },
        })
        .now_or_never(),
    );
    // It is empty: only this makes one.
    let _ = ground.links.0.set(app.clone());
    *APP.write() = Some(app.clone());
    let start = app.page.window_start();
    // None of them ends before the page does.
    std::mem::forget((
        keep_place(&app.stores.board),
        show_store(app.stores.sessions.store(), &SESSIONS),
        show_store(app.stores.board.store(), &BOARD),
        show_stores(&app),
        show_shared_stores(&app),
        follow_knowledge_graph(&app),
        follow_imports(&app),
        // A window that was built ahead has no kind yet, and is never the main one.
        open_system_menu(start.pop_out.is_none() && start.warm_kind.is_none()),
        // Before all others that hear the mouse.
        give_side_buttons(),
        // All three before the title bar, which keeps the presses on it from everything after it.
        aim_keyboard_menu(),
        mark_focus_by_key(),
        keep_held_button(),
        drag_by_title_bar(),
        keep_moving(),
    ));
    use_window_clipboard();
    use_installed_fonts();
    let (missed, screens) = (app.clone(), ground.screens.clone());
    ground
        .pushes
        .follow(&app.core, move || reload_lists(&missed, &screens));
    std::mem::forget(Rc::clone(&ground.pushes));
    app
}

/// The app, for a component of this crate.
pub fn use_app() -> App {
    use_context::<App>()
}

/// Gives every component below what the screens ask for. `connect` is called once for the page.
pub fn use_app_provider(connect: impl FnOnce() -> Rc<dyn CoreLink>) -> App {
    let app = use_hook(|| the_app(connect));
    use_context_provider(|| app.clone());
    use_core_provider(|| app.core.clone());
    let outside = app.links.clone();
    use_outside_provider(move || Rc::new(outside));
    use_context_provider(|| Rc::clone(&app.page));
    provide_screens(&app);
    provide_hooks_of_windows(&app);
    provide_hooks_of_forms(&app);
    provide_devtools(&app);
    app
}

fn provide_screens(app: &App) {
    use_main_window_provider(|| app.main.clone());
    use_frame_provider(|| app.frame.clone());
    use_terminal_page_provider(|| app.terminals.clone());
    use_windows_app_provider(|| app.windows.clone());
    let board = use_board_page_provider(|| app.board.clone());
    use_context_provider(|| board.drag_page());
    let help = use_hook(|| Rc::new(Help(FocusWay::follow())));
    provide_drag_help(help);
    provide_faults(use_hook(|| app.terminals.faults.clone()));
    use_command_terminal_page_provider(|| app.command.clone());
    use_terminals_page_provider(|| app.screens.terminals.clone());
    use_browser_app_provider(|| app.browser.clone());
    use_artifacts_app_provider(|| app.artifacts.clone());
    use_task_detail_app_provider(|| app.detail.clone());
    use_changes_app_provider(|| app.changes.clone());
    use_changes_list_outside_provider(|| app.around.clone());
    use_layout_app_provider(|| app.screens.layout.clone());
    use_sidebar_app_provider(|| app.screens.sidebar.clone());
    use_dialogs_app_provider(|| app.screens.dialogs.clone());
    use_stats_accounts_app_provider(|| app.screens.stats.clone());
    use_settings_tabs_app_provider(|| app.screens.settings.clone());
    use_workflows_app_provider(|| app.workflows.clone());
    use_knowledge_graph_app_provider(|| app.screens.graph.clone());
    use_pop_out_app_provider(|| app.pop_out.clone());
    use_context_provider(|| DialogPieces(Rc::new(AppPieces)));
    use_context_provider(|| BacklogStores {
        backlog: app.stores.backlog.clone(),
        board: app.stores.board.clone(),
        configs: app.stores.configs.clone(),
        pr_sign_ins: app.stores.pr_sign_ins.clone(),
        projects: app.stores.projects.store().clone(),
        sessions: app.stores.replica.store().clone(),
        toasts: app.stores.toasts.clone(),
        failures: Rc::clone(&app.failures),
        open_task: {
            let around = app.around.clone();
            Rc::new(move |project_id, task_id| around.open_task(project_id, task_id))
        },
    });
    use_context_provider(|| LinearScreens {
        setup_dialog: LinearSetupDialog,
        team_picker: LinearTeamPicker,
    });
}

/// What the hooks around terminals and windows ask for.
fn provide_hooks_of_windows(app: &App) {
    let stores = &app.stores;
    let timers = || Rc::clone(&app.windows.timers);
    let sessions = || stores.replica.store().clone();
    let projects = || stores.projects.store().clone();
    use_context_provider(|| app.main.pages());
    use_context_provider(|| Rc::clone(&app.inits));
    use_context_provider(DevicePixelRatio::of_browser);
    use_context_provider(|| app.find_bars.clone());
    use_context_provider(|| app.git_work.clone());
    use_context_provider(|| AgentDriveVeilPage {
        timers: timers(),
        sessions: sessions(),
        drives: stores.agent_drive.clone(),
    });
    use_context_provider(|| CommandBarPage {
        window: app.around.clone(),
        timers: timers(),
        sessions: sessions(),
        projects: projects(),
        pages: app.main.pages(),
    });
    use_context_provider(|| TerminalPanelPage {
        window: app.around.clone(),
        board: stores.board.store().clone(),
        sessions: sessions(),
        config: stores.configs.store().clone(),
        timers: timers(),
        frames: Rc::new(BrowserWindow),
    });
    use_context_provider(|| CyclePage {
        host: app.around.clone(),
        focus: Rc::new(BrowserTerminalFocus),
        timers: timers(),
        frames: Rc::new(BrowserWindow),
        sessions: sessions(),
        projects: projects(),
        pop_outs: stores.pop_outs.store().clone(),
        board: stores.board.store().clone(),
        overlays: Rc::new(app.windows.overlays.clone()),
    });
    use_context_provider(|| FocusedSessionsPage {
        window: app.around.clone(),
        board: stores.board.store().clone(),
        config: stores.configs.store().clone(),
        projects: projects(),
        sessions: sessions(),
        workflows: stores.workflows.store().clone(),
        workflows_page: stores.workflows_page.store().clone(),
        webgl: app.terminals.webgl.clone(),
        parked: Rc::clone(&app.terminals.parked),
        focused: Rc::clone(&app.terminals.focused),
    });
    use_context_provider(|| MobileStreamsPage {
        window: app.around.clone(),
        sessions: sessions(),
    });
}

/// What the hooks of dialogs, forms and links ask for.
fn provide_hooks_of_forms(app: &App) {
    let stores = &app.stores;
    let shortcuts = use_context_provider(|| Shortcuts {
        config: stores.configs.store().clone(),
        rebind: window_wide::rebind_capture(),
        page: Rc::new(BrowserInput),
        is_mac: is_mac(),
    });
    provide_dictation(app, shortcuts);
    use_context_provider(|| app.task_links.clone());
    use_context_provider(|| app.branches.clone());
    use_context_provider(|| app.branches.base_refs.clone());
    use_context_provider(|| AddProject {
        window: app.around.clone(),
        ssh: stores.ssh_hosts.store().clone(),
    });
    use_context_provider(|| LeftoverRecheckPage {
        leftovers: stores.leftover_processes.clone(),
        toasts: stores.toasts.store().clone(),
        timers: Rc::clone(&app.windows.timers),
        clock: Rc::new(BrowserPage),
        spawn: app.around.clone(),
    });
}
