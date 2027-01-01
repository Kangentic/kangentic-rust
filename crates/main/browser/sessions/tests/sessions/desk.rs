//! An app with windows that mount and close panes when they are told to.

use std::collections::BTreeMap;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use kangentic_browser_sessions::drive::pane_driver::{DriveRefusal, DriveTier};
use kangentic_browser_sessions::drive::passkeys::PasskeyGuard;
use kangentic_browser_sessions::lanes::OpenLane;
use kangentic_browser_sessions::lanes::design_browser::DesignBrowser;
use kangentic_browser_sessions::pane::pane_detach::PaneDetacher;
use kangentic_browser_sessions::pane::pane_opener::{
    BrowserOverrides, CurrentProject, OpenPaneData, OpenPaneInput, OpenerHost, PaneCaller,
    PaneOpener, PaneOpenerParts, ServedBuild,
};
use kangentic_browser_sessions::pane::pane_reasons::PaneReasons;
use kangentic_browser_sessions::pane::pop_out::PopOutWindows;
use kangentic_browser_sessions::registry::guests::{Guest, GuestKind, Guests};
use kangentic_browser_sessions::registry::state_files::BrowserUrlStore;
use kangentic_browser_sessions::registry::{
    BrowserPaneEntry, BrowserSurfaceKind, PaneRegistry, PaneUnregisterReason, RegisterSurface,
};
use kangentic_shared_domain::browser::browser_partition_for_owner;
use kangentic_shared_domain::browser::{
    ResolvedBrowserAutomationConfig, resolve_browser_automation_config,
};
use kangentic_shared_types::{BrowserPaneOpenPurpose, BrowserPaneVisibility};

use crate::fakes::{Answer, FakePage, World};
use crate::stores::MemoryFiles;

pub const PROJECT: &str = "proj-1";
pub const TASK: &str = "task-1";
pub const SESSION: &str = "sess-a";
pub const APP: &str = "http://localhost:5173/";

pub struct AppFacts {
    pub current: CurrentProject,
    pub overrides: Option<BrowserOverrides>,
    pub tasks: Vec<String>,
    pub terminals: Vec<String>,
    pub build: Option<ServedBuild>,
    /// The tasks whose window is open.
    pub details: Vec<String>,
    pub folder_exists: bool,
    pub has_window: bool,
    /// Whether a window that is told to open or close a pane does it.
    pub mounts: bool,
    pub closes: bool,
    /// What the pane it mounts is like.
    pub visibility: BrowserPaneVisibility,
    pub refuses_attach: bool,
    pub refuses_size: bool,
    /// How long the page takes until an agent can drive it.
    pub slow_ms: u64,
    /// `open task-1 for-user guarded`, `close proj-1 task-1`, `settings`.
    pub heard: Vec<String>,
}

pub struct FakeApp {
    facts: Mutex<AppFacts>,
    guests: Arc<Guests>,
    registry: Arc<PaneRegistry>,
    passkeys: Arc<PasskeyGuard>,
    urls: BrowserUrlStore,
}

impl FakeApp {
    pub fn change<Out>(&self, change: impl FnOnce(&mut AppFacts) -> Out) -> Out {
        change(&mut self.facts.lock().unwrap())
    }

    fn hears(&self, line: String) {
        self.change(|app| app.heard.push(line));
    }

    pub fn mount(&self, project: &str, owner: &str, url: &str) -> (BrowserPaneEntry, FakePage) {
        let page = FakePage::at(url);
        let (visibility, refuses_attach, refuses_size, slow_ms) = self.change(|app| {
            (
                app.visibility,
                app.refuses_attach,
                app.refuses_size,
                app.slow_ms,
            )
        });
        if slow_ms > 0 {
            page.answer(
                "Page.enable",
                Answer::After(slow_ms, Ok(serde_json::json!({}))),
            );
        }
        if refuses_size {
            page.answer("Emulation.setDeviceMetricsOverride", Answer::Refuse("no"));
        }
        page.change(|page| page.refuses_attach = refuses_attach);
        let jar = browser_partition_for_owner(Some(project), Some(owner));
        let guest = self
            .guests
            .add(GuestKind::Pane, &jar, Arc::new(page.clone()));
        let entry = self.registry.register(RegisterSurface {
            owner_session_id: Some(SESSION.to_owned()),
            task_id: owner.to_owned(),
            project_id: Some(project.to_owned()),
            guest: guest.id,
            url: Some(url.to_owned()),
            handle: None,
            kind: None,
            visibility: Some(visibility),
        });
        (entry, page)
    }
}

impl OpenerHost for FakeApp {
    fn current_project(&self) -> CurrentProject {
        self.change(|app| app.current.clone())
    }
    fn project_path(&self, project_id: &str) -> Option<PathBuf> {
        Some(folder_of(project_id))
    }
    fn folder_exists(&self, _folder: &Path) -> bool {
        self.change(|app| app.folder_exists)
    }
    fn browser_overrides(&self, _project: &Path) -> Option<BrowserOverrides> {
        self.hears("settings".to_owned());
        self.change(|app| app.overrides.clone())
    }
    fn task_exists(&self, _project_id: &str, task_id: &str) -> bool {
        self.change(|app| app.tasks.iter().any(|task| task == task_id))
    }
    fn command_terminal_live(&self, _project_id: &str, slot: &str) -> bool {
        self.change(|app| app.terminals.iter().any(|live| live == slot))
    }
    fn served_build(&self, task_id: &str) -> Option<ServedBuild> {
        assert_eq!(task_id, TASK);
        self.change(|app| app.build.clone())
    }
    fn detail_is_open(&self, _project_id: &str, task_id: &str) -> bool {
        self.change(|app| app.details.iter().any(|task| task == task_id))
    }
    fn request_open(&self, project_id: &str, owner: &str, purpose: BrowserPaneOpenPurpose) -> bool {
        let guarded = if self
            .passkeys
            .is_under_agent_control(Some(project_id), owner)
        {
            " guarded"
        } else {
            ""
        };
        let purpose = serde_json::to_value(purpose).unwrap();
        self.hears(format!(
            "open {owner} {}{guarded}",
            purpose.as_str().unwrap()
        ));
        let (has_window, mounts) = self.change(|app| (app.has_window, app.mounts));
        let is_there = self
            .registry
            .by_task(owner, Some(project_id))
            .iter()
            .any(|entry| entry.kind == BrowserSurfaceKind::Pane);
        if has_window && mounts && !is_there {
            // As a pane does it: at the saved address, and with none it stays empty.
            if let Some(url) = self.urls.get(&folder_of(project_id), owner) {
                self.mount(project_id, owner, &url);
            }
        }
        has_window
    }
    fn request_close(&self, project_id: &str, owners: &[String]) -> bool {
        self.hears(format!("close {project_id} {}", owners.join(",")));
        let (has_window, closes) = self.change(|app| (app.has_window, app.closes));
        if has_window && closes {
            for owner in owners {
                for entry in self.registry.by_task(owner, None) {
                    if entry.kind == BrowserSurfaceKind::Pane {
                        self.registry
                            .unregister_guest(entry.guest, PaneUnregisterReason::RendererUnmount);
                    }
                }
            }
        }
        has_window
    }
}

pub fn folder_of(project: &str) -> PathBuf {
    PathBuf::from(format!("/projects/{project}"))
}

pub fn config() -> ResolvedBrowserAutomationConfig {
    resolve_browser_automation_config(None)
}

pub struct Desk {
    world: World,
    pub app: Arc<FakeApp>,
    pub urls: BrowserUrlStore,
    pub reasons: Arc<PaneReasons>,
    pub designs: Arc<DesignBrowser>,
    pub opener: Arc<PaneOpener>,
    pub detacher: PaneDetacher,
}

impl Deref for Desk {
    type Target = World;

    fn deref(&self) -> &World {
        &self.world
    }
}

impl Desk {
    /// The project is open, the task is on its board and there is a default address.
    pub fn new() -> Self {
        let world = World::new();
        let urls = BrowserUrlStore::new(MemoryFiles::with(&BTreeMap::new()));
        let app = Arc::new(FakeApp {
            facts: Mutex::new(AppFacts {
                current: CurrentProject {
                    id: Some(PROJECT.to_owned()),
                    path: Some(folder_of(PROJECT)),
                },
                overrides: Some(BrowserOverrides {
                    enabled: None,
                    default_url: Some("http://localhost:3000".to_owned()),
                }),
                tasks: vec![TASK.to_owned()],
                terminals: Vec::new(),
                build: None,
                details: Vec::new(),
                folder_exists: true,
                has_window: true,
                mounts: true,
                closes: true,
                visibility: BrowserPaneVisibility::Showing,
                refuses_attach: false,
                refuses_size: false,
                slow_ms: 0,
                heard: Vec::new(),
            }),
            guests: Arc::clone(&world.guests),
            registry: Arc::clone(&world.registry),
            passkeys: Arc::clone(&world.passkeys),
            urls: urls.clone(),
        });
        let reasons = Arc::new(PaneReasons::default());
        let designs = Arc::new(DesignBrowser::new(
            Arc::clone(&world.registry),
            Arc::clone(&world.lanes),
            Arc::clone(&reasons),
            Arc::clone(&world.told) as _,
        ));
        let opener = Arc::new(PaneOpener::new(PaneOpenerParts {
            registry: Arc::clone(&world.registry),
            driver: Arc::clone(&world.driver),
            lanes: Arc::clone(&world.lanes),
            designs: Arc::clone(&designs),
            reasons: Arc::clone(&reasons),
            passkeys: Arc::clone(&world.passkeys),
            pop_outs: Arc::clone(&world.pop_outs) as Arc<dyn PopOutWindows>,
            urls: urls.clone(),
        }));
        opener.set_host(Some(Arc::clone(&app) as Arc<dyn OpenerHost>));
        Self {
            detacher: PaneDetacher::new(Arc::clone(&opener), Arc::clone(&world.sizes)),
            world,
            app,
            urls,
            reasons,
            designs,
            opener,
        }
    }

    /// What the windows heard since the last time, without the reads of the settings.
    pub fn heard(&self) -> Vec<String> {
        let mut heard = self.app.change(|app| std::mem::take(&mut app.heard));
        heard.retain(|line| line != "settings");
        heard
    }

    /// Each pane that registers from now on goes after 10 ms.
    pub fn panes_go_at_once(&self) {
        let registry = Arc::downgrade(&self.registry);
        let goes = move |entry: &BrowserPaneEntry| {
            let (registry, handle) = (registry.clone(), entry.session_id.clone());
            tokio::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                let registry = registry.upgrade().unwrap();
                registry.unregister(&handle, PaneUnregisterReason::RendererUnmount);
            });
        };
        self.registry
            .set_pane_registered_handler(Some(Arc::new(goes)));
    }

    pub fn saved(&self, owner: &str) -> Option<String> {
        self.urls.get(&folder_of(PROJECT), owner)
    }

    pub fn go_to_other_project(&self) {
        self.app
            .change(|app| app.current = CurrentProject::default());
    }

    pub async fn lane(&self, owner: &str, url: &str) -> String {
        let lane = self.lanes.open(OpenLane {
            task_id: owner.to_owned(),
            project_id: PROJECT.to_owned(),
            owner_session_id: Some(SESSION.to_owned()),
            url: url.to_owned(),
        });
        let lane = lane.await.ok().unwrap();
        self.windows
            .at(self.windows.count() - 1)
            .page
            .change(|page| page.url = Ok(url.to_owned()));
        lane.lane_id
    }

    pub async fn open(&self, input: OpenPaneInput) -> Result<OpenPaneData, DriveRefusal> {
        self.opener.open(input).await
    }

    /// Whether an agent has the task's page.
    pub fn is_agents(&self, owner: &str) -> bool {
        self.passkeys.is_under_agent_control(Some(PROJECT), owner)
    }

    pub fn guest_of(&self, handle: &str) -> Arc<Guest> {
        let entry = self.registry.get(handle).unwrap();
        self.guests.live(entry.guest).unwrap()
    }
}

pub fn caller(owner: &str) -> PaneCaller {
    PaneCaller {
        project_id: PROJECT.to_owned(),
        session_id: Some(SESSION.to_owned()),
        task_id: Some(owner.to_owned()),
        capability: DriveTier::Navigate,
        config: config(),
    }
}

/// An open for the user.
pub fn asks(owner: &str, url: Option<&str>) -> OpenPaneInput {
    OpenPaneInput {
        caller: caller(owner),
        url: url.map(str::to_owned),
        purpose: BrowserPaneOpenPurpose::ForUser,
        reason: "checking the app".to_owned(),
        for_capture: false,
    }
}

pub fn for_own_work(input: OpenPaneInput) -> OpenPaneInput {
    OpenPaneInput {
        purpose: BrowserPaneOpenPurpose::OwnWork,
        ..input
    }
}
