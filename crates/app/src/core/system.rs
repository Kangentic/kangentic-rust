//! `system.ts`: the settings, the agents that are installed, the commands an agent finds, the shells and the version.
//!
//! The dialogs, the clipboard, the notices and the window itself are in `desktop_side.rs`.

use std::rc::Rc;
use std::sync::Arc;

use kangentic_accounts::config_changed::AccountsConfigChanges;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::which::look_up_on_path;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::shared::child_env::process_environment;
use kangentic_app_messages_sessions::system::Broadcasts;
use kangentic_app_messages_sessions::system::agent_commands::AgentCommandMessages;
use kangentic_app_messages_sessions::system::agents::{
    AgentHosts, AgentMessages, AppAgentCatalog, AppNamingAgent, follow_agent_list,
};
use kangentic_app_messages_sessions::system::handoffs::HandoffMessages;
use kangentic_app_messages_sessions::system::settings::{
    AppSettingsFollowers, MobileBridge, SettingsMessages, WantedMobileBridge,
};
use kangentic_app_messages_sessions::system::shell::ShellMessages;
use kangentic_app_services::open_path::PathOpener;
use kangentic_app_services::project_create::ProjectMcpConfig;
use kangentic_pty_lifecycle::spawn::shell_resolver::ShellResolver;
use tokio::sync::mpsc;

use super::agents::home_folder;
use super::desk::Desk;
use super::git::Writers;
use super::outside::Log;
use super::own_files::OwnFiles;
use super::parts::Sides;
use super::projects::ProjectWorkers;
use super::shared::{Facts, MainPage, OnTheDesk, Shared};
use crate::dev::IS_DEV;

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
            plan_approvals: {
                let writer = Rc::clone(&shared.agents.plan_approvals);
                Rc::new(move || writer.refresh(None))
            },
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
            hosts: desk
                .hosts
                .get()
                .map(|hosting| Rc::new(hosting) as Rc<dyn AgentHosts>),
            naming: Rc::new(AppNamingAgent {
                agent: Rc::clone(&writers.agent),
                settings,
            }),
            slots: Arc::clone(&writers.slots),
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
                badge: Rc::new(shared.badge.clone()),
                windows: Rc::new(shared.window.clone()),
                shortcuts: Rc::new(shared.desktop.clone()),
                is_dev_build: IS_DEV,
            }),
            agents,
            commands: Rc::new(AgentCommandMessages {
                open: Rc::new(shared.projects.open.clone()),
                // It looks in every folder above the project, and one of those is the owner's own.
                files: Arc::new(OwnFiles(paths.guard().clone())),
                platform,
                home: home_folder(paths.config_dir()),
            }),
            shell: Rc::new(shells(desk, shared, sides, platform)),
            handoffs: Rc::new(HandoffMessages {
                repos: shared.repos(),
            }),
        }
    }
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
            shell: Rc::new(shared.desktop.clone()),
            timers: Rc::clone(&desk.timers),
            background: Rc::new(OnTheDesk),
            reports: shared.reports.clone(),
        },
        links: Rc::new(shared.desktop.clone()),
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

/// The phones, which are not linked yet.
struct NotHere;

impl MobileBridge for NotHere {
    fn reconcile(&self, _wanted: WantedMobileBridge) {}
}
