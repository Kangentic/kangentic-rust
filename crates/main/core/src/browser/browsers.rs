//! The app's browser: the pages that people and agents open, and what the app keeps about them.
//!
//! Only the lists are made here. A page, a jar and a hidden window exist once somebody asks for the first one.

use std::rc::Rc;
use std::sync::{Arc, OnceLock, Weak};

use jiff::Timestamp;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_core::server::BrowserParts;
use kangentic_agent_mcp_http::tools::browser_tools::{HistoryDirection, PageHistory};
use kangentic_analytics::analytics::renderer_classification::RendererClassification;
use kangentic_analytics::analytics::usage::UsageAnalytics;
use kangentic_artifacts::page::live_link_guests::LiveLinkGuests;
use kangentic_browser_cdp::{CpuSpeedLimit, HostGapMark, Machine, ShotFolder};
use kangentic_browser_pane::PaneSystem;
use kangentic_browser_sessions::cookies::jar_seeder::JarSeeder;
use kangentic_browser_sessions::cookies::jar_sweep::{
    JarOwners, read_task_ids, sweep_orphaned_jars,
};
use kangentic_browser_sessions::cookies::pane_jars::{PaneCookieJars, PaneSavedJars};
use kangentic_browser_sessions::drive::agent_input::AgentInputSignal;
use kangentic_browser_sessions::drive::drive_failures::FailureSources;
use kangentic_browser_sessions::drive::drive_queue::GuestDriveQueues;
use kangentic_browser_sessions::drive::engine::{BrowserEngine, browser_engine};
use kangentic_browser_sessions::drive::pane_driver::{PaneDriver, PaneDriverParts};
use kangentic_browser_sessions::drive::passkeys::{PasskeyGuard, PasskeyGuardParts};
use kangentic_browser_sessions::drive::throttle::Throttles;
use kangentic_browser_sessions::drive::viewport::{Viewports, ViewportsParts};
use kangentic_browser_sessions::host::app_reports::{AppReports, AppReportsParts};
use kangentic_browser_sessions::host::display_server::DisplayServer;
use kangentic_browser_sessions::host::machine_state::WakeClock;
use kangentic_browser_sessions::host::outside::{HostGap, HostSchedule, Reports};
use kangentic_browser_sessions::lanes::design_browser::DesignBrowser;
use kangentic_browser_sessions::lanes::idle_sweep::{IdleBrowserSweep, IdleSweepParts};
use kangentic_browser_sessions::lanes::{LaneManager, LaneManagerParts};
use kangentic_browser_sessions::pane::annotation_drafts::{AnnotationDrafts, LocalDisk};
use kangentic_browser_sessions::pane::guest_policy::GuestPolicy;
use kangentic_browser_sessions::pane::pane_detach::PaneDetacher;
use kangentic_browser_sessions::pane::pane_opener::{PaneOpener, PaneOpenerParts};
use kangentic_browser_sessions::pane::pane_pages::{PaneHiddenPages, PanePages};
use kangentic_browser_sessions::pane::pane_reasons::PaneReasons;
use kangentic_browser_sessions::pane::pop_out::PopOutWindows;
use kangentic_browser_sessions::registry::PaneRegistry;
use kangentic_browser_sessions::registry::guest_stores::{
    GuestCrashes, ThrottleOwners, ViewportOverrides,
};
use kangentic_browser_sessions::registry::guests::{Guest, Guests};
use kangentic_browser_sessions::registry::state_files::{
    BrowserUrlStore, CommandTerminalBrowserStore,
};
use kangentic_design_serve::DesignServes;
use kangentic_ipc_handlers::app::Background as _;
use kangentic_ipc_handlers::browser::{
    AppBrowser, BrowserMessages, BrowserParts as MessageParts, DiskCaptures,
};
use kangentic_ipc_handlers::main_thread::MainThread;
use kangentic_ipc_handlers::register_all::messages::browser;
use kangentic_ipc_handlers::tasks::task_detail_ownership::TaskDetails;
use kangentic_ipc_task_lifecycle::tasks::task_windows::SessionBrowsers;
use kangentic_shared_domain::browser::resolve_browser_automation_config;
use kangentic_startup::windows::{
    agent_input_sender, is_embedded_browser_permission_allowed, viewport_override_sender,
};
use kangentic_transition_engine::main_thread::MainThread as TransitionThread;
use kangentic_transition_engine::sessions::session_lifecycle::BrowserPanes;
use tokio::runtime::Handle;

use crate::desk::Desk;
use crate::git::NoUsage;
use crate::outside::Log;
use crate::reports;
use crate::shared::{AppProjects, OnTheDesk, Shared};
use crate::thread::Registry;
use kangentic_browser_window_panes::messages::{PaneMessages, answer};
use kangentic_browser_window_panes::outside::{BrowserFiles, Downloads, HiddenInMain};
use kangentic_browser_window_panes::popups::Popups;
use kangentic_browser_window_panes::shown::{
    NewsOfGuests, PanesAhead, PartsOfPanes, ShownPanes, ViewersInWindows,
};
use kangentic_browser_window_panes::windows::{Places, WindowsOfBrowser};
use kangentic_window_link::Happened;

/// The one set of browser parts of the app.
pub struct BrowserSide {
    /// `browserPaneRegistry`
    pub registry: Arc<PaneRegistry>,
    /// The hidden pages of the agents.
    pub lanes: Arc<LaneManager>,
    /// Why each pane was opened.
    pub reasons: Arc<PaneReasons>,
    /// The pages of the Design agents.
    pub designs: Arc<DesignBrowser>,
    pub parts: BrowserParts,
    /// All of it, as the messages of the pages see it.
    pub app: AppBrowser,
    /// The guests that show a live page an agent saved.
    pub live_links: Arc<LiveLinkGuests>,
    #[cfg_attr(
        not(feature = "devtools"),
        expect(dead_code, reason = "only the tools for developers read it")
    )]
    pub jars: Arc<PaneCookieJars>,
    pub upkeep: BrowserUpkeep,
    pub passkeys: Arc<PasskeyGuard>,
    shown: Arc<ShownPanes>,
    /// The desk holds the one of them, and all else only finds it.
    _popups: Rc<Popups>,
}

/// What the start and the end of the app do with the browser.
#[derive(Clone)]
pub struct BrowserUpkeep {
    idle: Arc<IdleBrowserSweep>,
    lanes: Arc<LaneManager>,
    app: AppBrowser,
    owners: Arc<OwnersOfJars>,
    wake: Arc<WakeClock>,
    runtime: Handle,
}

impl BrowserUpkeep {
    /// `noteWake()`
    pub fn note_wake(&self, now: i64) {
        self.wake.note_wake(now);
    }

    /// `startIdleBrowserSweep`
    pub fn start_idle_sweep(&self, is_enabled: impl Fn() -> bool + Send + Sync + 'static) {
        self.idle.start_once(is_enabled);
    }

    /// `destroyAllLanes`
    pub fn destroy_lanes(&self) {
        self.idle.stop();
        self.lanes.destroy_all();
    }

    /// `sweepOrphanedBrowserPartitions`. It reads the disk and the databases on threads of its own.
    pub fn sweep_jars(&self) -> impl Future<Output = ()> + use<> {
        let jars = Arc::clone(&self.app.saved_jars);
        let owners = Arc::clone(&self.owners);
        let now = Timestamp::now().as_millisecond();
        let swept = self.runtime.spawn(sweep_orphaned_jars(jars, owners, now));
        async move {
            // It says itself what went wrong.
            let _ = swept.await;
        }
    }
}

impl BrowserSide {
    /// Must be called on the desk's thread.
    pub fn new(desk: &Desk, shared: &Shared, usage: &Arc<UsageAnalytics>) -> Self {
        let runtime = &desk.runtime;
        let machine: Arc<dyn Machine> = Arc::new(ThisComputer);
        let classes = Arc::<RendererClassification>::default();
        let reports: Arc<dyn Reports> = Arc::new(AppReports::new(AppReportsParts {
            errors: Arc::new(Log),
            events: Arc::new(NoUsage),
            usage: Arc::clone(usage),
            pages: Arc::clone(&classes),
        }));
        let link = &desk.window;
        let panes = Arc::new(link.panes.clone());
        let system: Arc<dyn PaneSystem> = panes.clone();
        // An app has one.
        let _ = PANES.set(Arc::downgrade(&system));
        let policy = Arc::new(GuestPolicy {
            is_permission_allowed: Box::new(is_embedded_browser_permission_allowed),
            disk: Arc::new(Downloads),
        });
        let pages = Arc::new(PanePages::new(
            panes.clone(),
            Arc::clone(&policy),
            runtime.clone(),
        ));
        let hidden = Arc::new(HiddenInMain {
            link: link.clone(),
            pushes: desk.pushes.clone(),
            popups: OnceLock::new(),
        });
        let jars = Arc::new(PaneCookieJars::new(Arc::clone(&pages), hidden.clone()));
        let windows = Arc::new(WindowsOfBrowser::new(
            &shared.desktop,
            &desk.pushes,
            &shared.pop_outs,
            &OnTheDesk,
        ));
        let pop_outs: Arc<dyn PopOutWindows> = windows.clone();

        let guests = Arc::new(Guests::new(Arc::clone(&machine), runtime.clone()));
        let overrides = Arc::<ViewportOverrides>::default();
        let owners = Arc::<ThrottleOwners>::default();
        let registry = Arc::new(PaneRegistry::new(
            Arc::clone(&guests),
            Arc::clone(&overrides),
            Arc::clone(&owners),
            Arc::clone(&reports),
        ));
        let input = Arc::new(AgentInputSignal::new(runtime.clone()));
        let queues = Arc::new(GuestDriveQueues::new(runtime.clone()));
        let crashes = Arc::<GuestCrashes>::default();
        let wake = reports::here().map(|reports| Arc::clone(&reports.wake));
        let wake = wake.unwrap_or_default();
        let passkeys = Arc::new(PasskeyGuard::new(PasskeyGuardParts {
            input: Arc::clone(&input),
            queues: Arc::clone(&queues),
            throttles: Arc::clone(&owners),
            sizes: Arc::clone(&overrides),
            reports: Arc::clone(&reports),
        }));
        let driver = Arc::new(PaneDriver::new(PaneDriverParts {
            guests: Arc::clone(&guests),
            registry: Arc::clone(&registry),
            input: Arc::clone(&input),
            queues: Arc::clone(&queues),
            crashes: Arc::clone(&crashes),
            passkeys: Arc::clone(&passkeys),
            failure_sources: FailureSources {
                reports: Arc::clone(&reports),
                schedule: Arc::new(ThisComputer),
                pop_outs: Arc::clone(&pop_outs),
                wake: Arc::clone(&wake),
                display_server: DisplayServer::Other,
            },
            runtime: runtime.clone(),
        }));
        let seeder = Arc::new(JarSeeder::new(jars.clone(), machine, runtime.clone()));
        let reasons = Arc::<PaneReasons>::default();
        let of_panes = Arc::new(PartsOfPanes {
            pages: Arc::clone(&pages),
            guests: Arc::clone(&guests),
            registry: Arc::clone(&registry),
            input: Arc::clone(&input),
            crashes: Arc::clone(&crashes),
            passkeys: Arc::clone(&passkeys),
            classes,
            seeder: Arc::clone(&seeder),
            reasons: Arc::clone(&reasons),
            windows: Arc::clone(&windows),
            lanes: OnceLock::new(),
            opener: OnceLock::new(),
        });
        let live_links = Arc::<LiveLinkGuests>::default();
        let shown = ShownPanes::new(
            Arc::clone(&of_panes),
            Arc::clone(&live_links),
            (link.clone(), desk.pushes.clone()),
            runtime.clone(),
        );
        let lanes = Arc::new(LaneManager::new(LaneManagerParts {
            windows: Arc::new(PaneHiddenPages::new(pages, hidden.clone())),
            guests: Arc::clone(&guests),
            registry: Arc::clone(&registry),
            seeder: Arc::clone(&seeder),
            input: Arc::clone(&input),
            crashes: Arc::clone(&crashes),
            passkeys: Arc::clone(&passkeys),
            reports: Arc::clone(&reports),
            runtime: runtime.clone(),
        }));
        let stays = Arc::downgrade(&shown);
        lanes.set_keeper(Some(Arc::new(move |guest| {
            stays.upgrade()?.keep_page(guest)
        })));
        let viewports = Arc::new(Viewports::new(ViewportsParts {
            guests: Arc::clone(&guests),
            overrides: Arc::clone(&overrides),
            lanes: Arc::clone(&lanes),
            pop_outs: Arc::clone(&pop_outs),
            places: Arc::new(Places {
                windows,
                shown: Arc::clone(&shown),
            }),
            passkeys: Arc::clone(&passkeys),
        }));
        let designs = Arc::new(DesignBrowser::new(
            Arc::clone(&registry),
            Arc::clone(&lanes),
            Arc::clone(&reasons),
            Arc::clone(&reports),
        ));
        let files = Arc::new(BrowserFiles(Arc::clone(&desk.writer)));
        let opener = Arc::new(PaneOpener::new(PaneOpenerParts {
            registry: Arc::clone(&registry),
            driver: Arc::clone(&driver),
            lanes: Arc::clone(&lanes),
            designs: Arc::clone(&designs),
            reasons: Arc::clone(&reasons),
            passkeys: Arc::clone(&passkeys),
            pop_outs: Arc::clone(&pop_outs),
            urls: BrowserUrlStore::new(files.clone()),
        }));
        // Each is set once, here.
        let _ = of_panes.lanes.set(Arc::clone(&lanes));
        let _ = of_panes.opener.set(Arc::clone(&opener));
        let popups = Popups::new(
            &shared.desktop,
            Arc::clone(&shown),
            policy,
            Rc::new(OnTheDesk),
        );
        let to_popups = MainThread::of(&popups, &OnTheDesk);
        shown.open_windows_with(to_popups.clone());
        // Set once, here.
        let _ = hidden.popups.set(to_popups);
        let news = Arc::new(NewsOfGuests(Arc::downgrade(&shown)));
        input.set_sender(Some(agent_input_sender(news.clone())));
        overrides.set_sender(Some(viewport_override_sender(news)));
        let left = Arc::clone(&shown);
        shared.desktop.on_happened(Rc::new(move |window, what| {
            if matches!(what, Happened::StartedLoading | Happened::Closed) {
                left.page_left(window);
            }
        }));

        let app = AppBrowser {
            registry: Arc::clone(&registry),
            lanes: Arc::clone(&lanes),
            guests: Arc::clone(&guests),
            reasons: Arc::clone(&reasons),
            passkeys: Arc::clone(&passkeys),
            crashes,
            overrides,
            viewports: Arc::clone(&viewports),
            input: Arc::clone(&input),
            opener: Arc::clone(&opener),
            design: Arc::clone(&designs),
            pop_outs,
            addresses: Arc::new(BrowserUrlStore::new(files.clone())),
            layouts: Arc::new(CommandTerminalBrowserStore::new(files)),
            drafts: Arc::new(AnnotationDrafts::new(Arc::new(LocalDisk), runtime.clone())),
            saved_jars: Arc::new(PaneSavedJars(panes.clone())),
            seeder,
            panes,
            ahead: Arc::new(PanesAhead {
                panes: Arc::clone(&shown),
                numbers: shared.desktop.numbers.clone(),
            }),
        };
        let closes = Arc::clone(&opener);
        let idle = Arc::new(IdleBrowserSweep::new(IdleSweepParts {
            guests: Arc::clone(&guests),
            registry: Arc::clone(&registry),
            queues,
            input,
            reports,
            close: Arc::new(move |entry| closes.close_idle(entry)),
            runtime: runtime.clone(),
        }));
        Self {
            upkeep: BrowserUpkeep {
                idle,
                lanes: Arc::clone(&lanes),
                app: app.clone(),
                owners: Arc::new(OwnersOfJars(shared.projects.clone())),
                wake,
                runtime: runtime.clone(),
            },
            app,
            live_links,
            jars,
            passkeys,
            shown,
            _popups: popups,
            parts: BrowserParts {
                registry: Arc::clone(&registry),
                driver,
                viewports: Arc::clone(&viewports),
                throttles: Arc::new(Throttles::new(guests, owners)),
                detacher: Arc::new(PaneDetacher::new(Arc::clone(&opener), viewports)),
                opener,
                history: Arc::new(OwnHistory),
                engine: engine_of_panes,
                // The server reads the settings in place of this.
                config: Arc::new(|| resolve_browser_automation_config(None)),
            },
            registry,
            lanes,
            reasons,
            designs,
        }
    }

    /// The viewers of the artifacts that the app's windows show.
    pub fn viewers(&self) -> ViewersInWindows {
        ViewersInWindows(Arc::clone(&self.shown))
    }

    /// What a session holds of the browser.
    pub fn of_sessions(&self, desk: &Desk) -> BrowserPanes {
        BrowserPanes {
            main: TransitionThread {
                timers: Rc::clone(&desk.timers),
                spawn: Rc::new(|work| OnTheDesk.spawn(work)),
            },
            lanes: Arc::clone(&self.lanes),
            reasons: Arc::clone(&self.reasons),
            viewports: Arc::clone(&self.parts.viewports),
            throttles: Arc::clone(&self.parts.throttles),
        }
    }

    /// What a task has of the browser.
    pub fn of_tasks(&self) -> SessionBrowsers {
        SessionBrowsers {
            passkeys: Arc::clone(&self.passkeys),
            lanes: Arc::clone(&self.lanes),
            design: Arc::clone(&self.designs),
        }
    }
}

/// `registerBrowserHandlers`, and what the elements of the panes do in the original.
pub struct BrowserMessagesSide {
    messages: Rc<BrowserMessages>,
    panes: PaneMessages,
    app: AppBrowser,
    shown: Arc<ShownPanes>,
}

impl BrowserMessagesSide {
    pub fn new(
        desk: &Desk,
        shared: &Shared,
        browsers: &BrowserSide,
        (serves, details): (&DesignServes, &Rc<TaskDetails>),
    ) -> Self {
        let app = browsers.app.clone();
        let surfaces = Rc::new(app.clone());
        let messages = Rc::new(BrowserMessages::new(MessageParts {
            sessions: Rc::clone(&shared.agents.of_panes),
            surfaces: surfaces.clone(),
            stores: surfaces,
            settings: Rc::new(desk.configs.clone()),
            builds: Rc::new(serves.clone()),
            details: Rc::clone(details),
            window: Rc::new(shared.window.clone()),
            windows: Rc::new(shared.window.clone()),
            app: Rc::new(shared.running.clone()),
            repos: shared.repos(),
            files: Rc::new(DiskCaptures(Arc::new(SystemFiles))),
            terminal: Rc::clone(&shared.agents.paste),
            paste_errors: Rc::clone(&shared.agents.paste_errors),
            // No agent of 0.74.0 has a check for a paste.
            paste_verifier: Rc::new(|_| None),
            reports: shared.reports.clone(),
            platform: Platform::current(),
        }));
        Self {
            messages,
            panes: PaneMessages {
                panes: Arc::clone(&browsers.shown),
                desktop: shared.desktop.clone(),
            },
            app,
            shown: Arc::clone(&browsers.shown),
        }
    }

    pub fn register(&self, to: &mut Registry) {
        browser(to, &self.messages);
        answer(to, &self.panes);
        self.messages.connect(&self.app, &OnTheDesk);
        let (shown, desktop) = (Arc::clone(&self.shown), self.panes.desktop.clone());
        to.when_a_page_leaves(move |page| {
            // The main window's page had the number until now, or the next one has it already.
            let window = (page != desktop.main_page_id()).then_some(page);
            shown.page_left(window);
        });
    }
}

/// This computer, as far as the core can ask it.
struct ThisComputer;

/// The browser that draws the panes, from when the app has its [`BrowserSide`].
static PANES: OnceLock<Weak<dyn PaneSystem>> = OnceLock::new();

/// Read once. An update of the app leaves the running browser as it is.
fn engine_of_panes() -> BrowserEngine {
    static VERSION: OnceLock<Option<String>> = OnceLock::new();
    let version = VERSION.get_or_init(|| PANES.get()?.upgrade()?.browser_version());
    browser_engine(version.as_deref(), None)
}

impl Machine for ThisComputer {
    fn now(&self) -> Timestamp {
        Timestamp::now()
    }

    fn cpu_speed_limit(&self) -> CpuSpeedLimit {
        CpuSpeedLimit::Unknown
    }

    fn host_gap_mark(&self) -> HostGapMark {
        HostGapMark(Arc::new(()))
    }

    fn shot_folder(&self) -> Option<ShotFolder> {
        None
    }
}

impl HostSchedule for ThisComputer {
    fn mark(&self) -> HostGapMark {
        HostGapMark(Arc::new(()))
    }

    fn can_change(&self, _mark: &HostGapMark) -> bool {
        false
    }

    fn since(&self, _mark: &HostGapMark) -> HostGap {
        HostGap::Unknown
    }

    fn app_may_be_descheduled(&self) -> bool {
        false
    }
}

/// Each page has its own.
struct OwnHistory;

impl PageHistory for OwnHistory {
    fn can_go(&self, guest: &Guest, direction: HistoryDirection) -> bool {
        guest.page.can_go(direction == HistoryDirection::Back)
    }

    fn go(&self, guest: &Guest, direction: HistoryDirection) {
        guest.page.go(direction == HistoryDirection::Back);
    }
}

/// Which projects and tasks still have browser data. It has no part of the desk, because it is asked on another thread.
pub struct OwnersOfJars(pub AppProjects);

impl JarOwners for OwnersOfJars {
    fn projects(&self) -> Result<Vec<String>, String> {
        let projects = self.0.rows(|projects| projects.list_including_hidden());
        let projects = projects.map_err(|error| error.to_string())?;
        Ok(projects.into_iter().map(|project| project.id).collect())
    }

    fn task_ids(&self, project: &str) -> Option<Vec<String>> {
        read_task_ids(&self.0.databases.paths().project_database(project))
    }
}
