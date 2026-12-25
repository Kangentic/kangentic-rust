//! The app's browser panes, as a core without a browser has them: the lists are there and stay empty.
//!
//! `join-all` gives the panes, the hidden windows and the cookies, and then takes the stand-ins at the end away.

use std::path::Path;
use std::sync::Arc;

use jiff::Timestamp;
use kangentic_agent_core::server::BrowserParts;
use kangentic_analytics_push::analytics::usage::UsageAnalytics;
use kangentic_browser_driver::{CommandError, CpuSpeedLimit, HostGapMark, Machine, ShotFolder, Subscription};
use kangentic_browser_sessions::agent_input::AgentInputSignal;
use kangentic_browser_sessions::app_reports::{AppReports, AppReportsParts};
use kangentic_browser_sessions::app_windows::{AppWindow, Display, PanePlaces, PaneSizeReply};
use kangentic_browser_sessions::automation_config::resolve_browser_automation_config;
use kangentic_browser_sessions::cookies::{Cookie, CookieDetails, CookieJar, JarReply};
use kangentic_browser_sessions::design_browser::DesignBrowser;
use kangentic_browser_sessions::display_server::DisplayServer;
use kangentic_browser_sessions::drive_failures::FailureSources;
use kangentic_browser_sessions::drive_queue::GuestDriveQueues;
use kangentic_browser_sessions::engine::browser_engine;
use kangentic_browser_sessions::guest_stores::{GuestCrashes, ThrottleOwners, ViewportOverrides};
use kangentic_browser_sessions::guests::{Guest, Guests};
use kangentic_browser_sessions::hidden_pages::{HiddenPageReply, HiddenPageRequest, HiddenPages};
use kangentic_browser_sessions::jar_seeder::{CookieJars, JarSeeder};
use kangentic_browser_sessions::lanes::{LaneManager, LaneManagerParts};
use kangentic_browser_sessions::machine_state::WakeClock;
use kangentic_browser_sessions::outside::{HostGap, HostSchedule, Reports};
use kangentic_browser_sessions::pane_detach::PaneDetacher;
use kangentic_browser_sessions::pane_driver::{PaneDriver, PaneDriverParts};
use kangentic_browser_sessions::pane_opener::{PaneOpener, PaneOpenerParts};
use kangentic_browser_sessions::pane_reasons::PaneReasons;
use kangentic_browser_sessions::passkeys::PasskeyGuard;
use kangentic_browser_sessions::pop_out::{PopOutOwner, PopOutWindow, PopOutWindows};
use kangentic_browser_sessions::registry::PaneRegistry;
use kangentic_browser_sessions::state_files::{BrowserUrlStore, StateFiles};
use kangentic_browser_sessions::throttle::Throttles;
use kangentic_browser_sessions::viewport::{Viewports, ViewportsParts};
use kangentic_tool_server::browser_tools::{HistoryDirection, PageHistory};
use serde_json::Value;
use tokio::runtime::Handle;

use super::git::NoUsage;
use super::no_agents::NoPanes;
use super::outside::Log;

/// What an agent reads that opens a page all the same.
const NO_BROWSER: &str = "The core has no browser yet";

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
}

impl BrowserSide {
    pub fn new(runtime: &Handle, usage: &Arc<UsageAnalytics>) -> Self {
        let machine: Arc<dyn Machine> = Arc::new(NoPanes);
        let pop_outs: Arc<dyn PopOutWindows> = Arc::new(NoPanes);
        let reports: Arc<dyn Reports> = Arc::new(AppReports::new(AppReportsParts {
            errors: Arc::new(Log),
            events: Arc::new(NoUsage),
            usage: Arc::clone(usage),
            pages: Arc::default(),
        }));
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
        let crashes = Arc::<GuestCrashes>::default();
        let passkeys = Arc::new(PasskeyGuard::new(Arc::clone(&input), Arc::clone(&reports)));
        let driver = Arc::new(PaneDriver::new(PaneDriverParts {
            guests: Arc::clone(&guests),
            registry: Arc::clone(&registry),
            input: Arc::clone(&input),
            queues: Arc::new(GuestDriveQueues::new(runtime.clone())),
            crashes: Arc::clone(&crashes),
            passkeys: Arc::clone(&passkeys),
            failure_sources: FailureSources {
                reports: Arc::clone(&reports),
                schedule: Arc::new(NoPanes),
                pop_outs: Arc::clone(&pop_outs),
                wake: Arc::<WakeClock>::default(),
                display_server: DisplayServer::Other,
            },
            runtime: runtime.clone(),
        }));
        let lanes = Arc::new(LaneManager::new(LaneManagerParts {
            windows: Arc::new(NoPanes),
            guests: Arc::clone(&guests),
            registry: Arc::clone(&registry),
            seeder: Arc::new(JarSeeder::new(Arc::new(NoPanes), machine, runtime.clone())),
            input,
            crashes,
            passkeys: Arc::clone(&passkeys),
            reports: Arc::clone(&reports),
            runtime: runtime.clone(),
        }));
        let viewports = Arc::new(Viewports::new(ViewportsParts {
            guests: Arc::clone(&guests),
            overrides,
            lanes: Arc::clone(&lanes),
            pop_outs: Arc::clone(&pop_outs),
            places: Arc::new(NoPanes),
        }));
        let reasons = Arc::<PaneReasons>::default();
        let designs = Arc::new(DesignBrowser::new(
            Arc::clone(&registry),
            Arc::clone(&lanes),
            Arc::clone(&reasons),
            reports,
        ));
        // It has no host, so it refuses every page before it writes an address down.
        let opener = Arc::new(PaneOpener::new(PaneOpenerParts {
            registry: Arc::clone(&registry),
            driver: Arc::clone(&driver),
            lanes: Arc::clone(&lanes),
            designs: Arc::clone(&designs),
            reasons: Arc::clone(&reasons),
            passkeys,
            pop_outs,
            urls: BrowserUrlStore::new(Arc::new(NoPanes)),
        }));
        Self {
            parts: BrowserParts {
                registry: Arc::clone(&registry),
                driver,
                viewports: Arc::clone(&viewports),
                throttles: Arc::new(Throttles::new(guests, owners)),
                detacher: Arc::new(PaneDetacher::new(Arc::clone(&opener), viewports)),
                opener,
                history: Arc::new(NoPanes),
                engine: browser_engine(None, None),
                // The server reads the settings in place of this.
                config: Arc::new(|| resolve_browser_automation_config(None)),
            },
            registry,
            lanes,
            reasons,
            designs,
        }
    }
}

impl Machine for NoPanes {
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

impl HostSchedule for NoPanes {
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

impl HiddenPages for NoPanes {
    fn open(&self, _request: HiddenPageRequest) -> HiddenPageReply {
        Box::pin(async { Err(CommandError::new(NO_BROWSER)) })
    }
}

impl PopOutWindows for NoPanes {
    fn window_for(&self, _owner: &PopOutOwner) -> Option<Arc<dyn PopOutWindow>> {
        None
    }

    fn focus(&self, _owner: &PopOutOwner) {}

    fn open(&self, _owner: &PopOutOwner) -> Result<Option<Arc<dyn PopOutWindow>>, CommandError> {
        Err(CommandError::new(NO_BROWSER))
    }

    fn close(&self, _owner: &PopOutOwner) {}

    fn suppress_bounds_save(&self, _owner: &PopOutOwner) -> Subscription {
        Subscription::new(())
    }

    fn has_command_terminal(&self, _project_id: &str) -> bool {
        false
    }
}

impl PanePlaces for NoPanes {
    fn window_of(&self, _guest: &Guest) -> Option<Arc<dyn AppWindow>> {
        None
    }

    fn primary_display(&self) -> Option<Display> {
        None
    }

    fn host_zoom(&self, _guest: &Guest) -> f64 {
        1.0
    }

    fn measure_pane(&self, _guest: &Guest) -> PaneSizeReply {
        Box::pin(async { None })
    }
}

impl CookieJars for NoPanes {
    fn jar(&self, _partition: &str) -> Arc<dyn CookieJar> {
        Arc::new(Self)
    }
}

/// A jar with nothing in it.
impl CookieJar for NoPanes {
    fn is_open(&self) -> bool {
        false
    }

    fn cookies(&self) -> JarReply<Vec<Cookie>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn set(&self, _details: CookieDetails) -> JarReply<()> {
        Box::pin(async { Ok(()) })
    }

    fn flush(&self) -> JarReply<()> {
        Box::pin(async { Ok(()) })
    }
}

/// No pane has an address to keep.
impl StateFiles for NoPanes {
    fn read(&self, _file: &Path) -> Option<String> {
        None
    }

    fn write_json(&self, _file: &Path, _value: &Value, _source: &'static str) {}
}

impl PageHistory for NoPanes {
    fn can_go(&self, _guest: &Guest, _direction: HistoryDirection) -> bool {
        false
    }

    fn go(&self, _guest: &Guest, _direction: HistoryDirection) {}
}
