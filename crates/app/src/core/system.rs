//! `system.ts`: the settings, the agents that are installed, the commands an agent finds, the shells and the version.
//!
//! The dialogs, the clipboard, the notices and the window itself belong to the window's own program, so `join-all`
//! registers those. Nothing is opened or started for the user either, which waits for the test container.

use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_accounts::config_changed::AccountsConfigChanges;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::which::look_up_on_path;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::shared::child_env::process_environment;
use kangentic_agent_launch::launch::SummarizeSlots;
use kangentic_app_messages_sessions::system::Broadcasts;
use kangentic_app_messages_sessions::system::agent_commands::AgentCommandMessages;
use kangentic_app_messages_sessions::system::agents::{
    AgentMessages, AppAgentCatalog, AppNamingAgent, follow_agent_list,
};
use kangentic_app_messages_sessions::system::handoffs::HandoffMessages;
use kangentic_app_messages_sessions::system::settings::{
    AppBadge, AppSettingsFollowers, GlobalShortcuts, MobileBridge, SettingsMessages, WantedMobileBridge,
};
use kangentic_app_messages_sessions::system::shell::{ExternalLinks, ShellMessages};
use kangentic_app_services::app::Failure;
use kangentic_app_services::open_path::{PathOpener, SystemShell};
use kangentic_app_services::project_create::ProjectMcpConfig;
use kangentic_pty_lifecycle::spawn::shell_resolver::ShellResolver;
use tokio::sync::mpsc;

use super::desk::Desk;
use super::git::Writers;
use super::outside::Log;
use super::own_files::OwnFiles;
use super::parts::Sides;
use super::projects::ProjectWorkers;
use super::shared::{Facts, MainPage, OnTheDesk, Shared};

/// What somebody reads who wants something opened or started.
const NOT_OPENED: &str = "The core opens nothing in other programs yet";

/// The parts that answer.
pub struct SystemSide {
    pub settings: Rc<SettingsMessages>,
    pub agents: Rc<AgentMessages>,
    pub commands: Rc<AgentCommandMessages>,
    pub shell: Rc<ShellMessages>,
    pub handoffs: Rc<HandoffMessages>,
}

impl SystemSide {
    /// `accounts` hears which settings and agents changed.
    pub fn new(
        desk: &Desk,
        shared: &Shared,
        sides: &Sides<'_>,
        writers: &Writers,
        workers: &ProjectWorkers,
        tools_file: ProjectMcpConfig,
        accounts: &Arc<AccountsConfigChanges>,
    ) -> Self {
        let platform = Platform::current();
        let paths = desk.databases.paths();
        let settings = Rc::new(shared.settings.clone());
        let followers = AppSettingsFollowers {
            settings: desk.configs.clone(),
            runtime: Rc::clone(&workers.runtime),
            // No session waits for the approval of a plan.
            plan_approvals: Rc::new(|| {}),
            agent_list: sides.agents.list.clone(),
            accounts: Arc::clone(accounts),
            agents: Arc::clone(&sides.agents.registry),
            tools_file: Rc::new(tools_file),
            retrieval: Arc::clone(&sides.search.index),
            pull_requests: workers.pull_requests.clone(),
            fetches: workers.fetches.clone(),
        };
        let agents = Rc::new(AgentMessages {
            repos: shared.repos(),
            settings: settings.clone(),
            catalog: Rc::new(AppAgentCatalog {
                list: sides.agents.list.clone(),
                registry: Arc::clone(&sides.agents.registry),
            }),
            hosts: None,
            naming: Rc::new(AppNamingAgent {
                agent: Rc::clone(&writers.agent),
                settings,
            }),
            slots: Rc::new(SummarizeSlots::new()),
            timers: Rc::clone(&desk.timers),
            windows: Rc::new(shared.window.clone()),
            accounts: Rc::new(Arc::clone(accounts)),
            reports: shared.reports.clone(),
            error_facts: Rc::new(Facts),
        });
        follow(&agents, sides);
        Self {
            settings: Rc::new(SettingsMessages {
                repos: shared.repos(),
                settings: Rc::new(desk.configs.clone()),
                boards: Rc::new(desk.board_files.clone()),
                followers: Rc::new(followers),
                bridge: Rc::new(NotHere),
                badge: Rc::new(NotHere),
                windows: Rc::new(shared.window.clone()),
                shortcuts: Rc::new(NotHere),
                is_dev_build: cfg!(debug_assertions),
            }),
            agents,
            commands: Rc::new(AgentCommandMessages {
                open: Rc::new(shared.projects.open.clone()),
                // It looks in every folder above the project, and one of those is the owner's own.
                files: Arc::new(OwnFiles(paths.guard().clone())),
                platform,
                home: home(paths.config_dir()),
            }),
            shell: Rc::new(shells(desk, shared, sides, platform)),
            handoffs: Rc::new(HandoffMessages {
                repos: shared.repos(),
            }),
        }
    }
}

fn home(data_folder: &Path) -> String {
    data_folder.join("home").display().to_string()
}

/// The list of agents says from any thread that it changed, and the messages about it belong to this one.
fn follow(agents: &Rc<AgentMessages>, sides: &Sides<'_>) {
    let (changed, mut told) = mpsc::unbounded_channel::<()>();
    let telling = Rc::downgrade(agents);
    tokio::task::spawn_local(async move {
        while told.recv().await.is_some() {
            let Some(agents) = telling.upgrade() else { break };
            agents.inventory_changed();
        }
    });
    follow_agent_list(
        &sides.agents.list,
        &sides.agents.detection,
        Arc::new(Log),
        Arc::new(move || {
            // Fails only while the core ends.
            let _ = changed.send(());
        }),
    );
}

/// The shells are found by looking at the disk. Only those of WSL would need a program, and count as none.
fn shells(desk: &Desk, shared: &Shared, sides: &Sides<'_>, platform: Platform) -> ShellMessages {
    let environment = Arc::new(process_environment);
    let look_up = look_up_on_path(Arc::new(SystemFiles), environment.clone(), platform);
    let off_main = Arc::clone(&sides.git.off_main);
    ShellMessages {
        app_version: env!("CARGO_PKG_VERSION").to_owned(),
        shells: Rc::new(Rc::new(ShellResolver::new(
            look_up,
            Arc::clone(&off_main),
            environment,
            platform,
        ))),
        opener: PathOpener {
            shell: Rc::new(NotHere),
            timers: Rc::clone(&desk.timers),
            background: Rc::new(OnTheDesk),
            reports: shared.reports.clone(),
        },
        links: Rc::new(NotHere),
        files: Arc::new(SystemFiles),
        off_main,
        find_helper: Rc::new(|| None),
        platform,
    }
}

impl Broadcasts for MainPage {
    fn broadcast(&self, channel: &str) {
        kangentic_app_messages::app::Windows::broadcast(self, channel, &[]);
    }
}

/// The phones, the badge, the keys of the whole computer and the programs of the user, which `join-all` connects.
struct NotHere;

impl MobileBridge for NotHere {
    fn reconcile(&self, _wanted: WantedMobileBridge) {}
}

impl AppBadge for NotHere {
    fn refresh(&self) {}
}

/// Taking keys from the whole computer is the work of a program with a window, so the settings say that none can be.
impl GlobalShortcuts for NotHere {
    fn is_registered(&self, _accelerator: &str) -> bool {
        false
    }

    fn register(&self, _accelerator: &str) -> Result<bool, Failure> {
        Err("The core takes no keys of the computer yet".into())
    }

    fn unregister(&self, _accelerator: &str) {}
}

impl SystemShell for NotHere {
    fn open_path(&self, _path: &str) -> LocalBoxFuture<'static, Result<String, Failure>> {
        Box::pin(async { Ok(NOT_OPENED.to_owned()) })
    }

    fn show_item_in_folder(&self, _path: &str) {}
}

impl ExternalLinks for NotHere {
    fn open(&self, _url: &str) -> LocalBoxFuture<'static, Result<(), Failure>> {
        Box::pin(async { Err(NOT_OPENED.into()) })
    }
}
