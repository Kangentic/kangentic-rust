//! `src/main/remote/remote-hosting.ts`: puts the parts of this crate together. One [`RemoteHosting`] holds the
//! hosts' connections and hands out what answers for a project on a host.
//!
//! The original puts its resolvers in module variables of other files, and listens to the session manager.
//! Here they are fields, and whoever owns the session manager calls [`RemoteHosting::note_link`] and
//! [`RemoteHosting::links_were_lost`].

use std::collections::HashSet;
use std::sync::Arc;

use kangentic_agent_common::Platform;
use kangentic_agent_common::shared::paths::is_same_path;
use kangentic_git_core::process::remote_git::RemoteGitResolver;
use kangentic_remote_link::Later;
use kangentic_remote_link::link::remote_link::RemoteLinkState;
use kangentic_remote_link::process::{ProgramEnv, ProgramStarter};
use kangentic_remote_link::protocol::messages::{
    HelperMethod, HelperSnapshot, HostCommandRequest, HostCommandResult, HostFileWrite, HostInfo,
    HostProgramInfo, HostWriteResult, PathPresence, ReadFileResult, RemoteSessionRoute,
    RetireIfIdleResult,
};
use kangentic_shared_types::{Project, ProjectRemote};
use uuid::Uuid;

use crate::disk::Disk;
use crate::error::{HostError, Result};
use crate::files::host_files::HostFiles;
use crate::files::host_paths::RemoteProjectLookup;
use crate::files::host_transfer::{
    CommandAccessOf, HostAccess, HostAccessLookup, ProjectHosts, ServiceAccess,
};
use crate::git::host_git::{HostGitLookup, RemoteProjectFolder};
use crate::git::remote_worktrees::RemoteWorktreeResolver;
use crate::hosting::host_status::{DEFAULT_UNREACHABLE_AFTER, HostStatusBook};
use crate::hosting::install_identity::read_install_id;
use crate::hosting::port_forward_plan::{
    ListLeases, PortForwardPlan, PortForwardPlanDeps, ProjectHost,
};
use crate::hosting::program_update::{
    ProgramUpdateTiming, ProgramUpdater, ProgramUpdaterDeps, Release, UpdateHost, UpdateSessions,
};
use crate::hosting::remote_host_service::{
    CaptureKeyPrompt, EndSessions, InstallProgram, LiveSessions, ReadHostProgram,
    RemoteHostService, RemoteHostServiceDeps, SendToLinks, ssh_install,
};
use crate::report::Reporter;
use crate::sessions::host_agent_probe::{
    HostAgentProbe, HostCommandRunner, SpawnAgentProbe, probe_agent_on_host,
};
use crate::sessions::live_spawn_refusal::{HangUp, LetGoTerminals, LiveRefusalHost};
use crate::sessions::remote_launch::{LaunchHosts, RemoteLaunchResolver};
use crate::sessions::remote_session_relay::{RemoteSessionRelay, RemoteSessionRelayDeps};
use crate::ssh::ssh_client::default_ssh_client_paths;
use crate::ssh::ssh_host_admin::{AdminHosting, HostRows};
use crate::ssh::ssh_key_prompt::{KeyPromptDeps, capture_key_prompt, ssh_runner};
use crate::{Clock, Log};

mod connections;
#[cfg(test)]
mod tests;

pub use connections::HostEvents;
use connections::{Connections, HeldHosts};

/// `SAFE_POINT_EVENTS`: the events of the session manager that may bring an agent between two turns, which
/// [`UpdateSessions::on_session_change`] listens to.
pub const SAFE_POINT_EVENTS: [&str; 5] = [
    "activity",
    "turn-ended",
    "event",
    "session-changed",
    "session-removed",
];

/// The projects of this app, and what their sessions say of themselves.
pub trait HostedProjects: Send + Sync {
    /// `projects().list()`: without the hidden ones, whose host was removed.
    fn list(&self) -> Result<Vec<Project>>;
    /// `projects().listIncludingHidden()`. A hidden project is still one on a host.
    fn list_including_hidden(&self) -> Result<Vec<Project>>;
    /// The ids of `getRunningRemote()`, or `None` when the project has no database (`getExistingProjectDb`).
    fn running_remote_records(&self, project_id: &str) -> Result<Option<HashSet<String>>>;
}

/// How this app reaches a host for the first time.
pub struct SshPrograms {
    pub ssh_path: String,
    pub install: InstallProgram,
    pub capture_key_prompt: Option<CaptureKeyPrompt>,
}

impl SshPrograms {
    /// The `ssh` of this computer. `ssh_path` names another one.
    #[must_use]
    pub fn of_this_computer(
        ssh_path: Option<String>,
        platform: Platform,
        environment: &ProgramEnv,
        programs: &Arc<dyn ProgramStarter>,
        disk: &Arc<dyn Disk>,
        temporary_directory: String,
    ) -> Self {
        let ssh_path = ssh_path.unwrap_or_else(|| {
            let variables = environment();
            let system_root = variables
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case("SystemRoot"))
                .map(|(_, value)| value.as_str());
            default_ssh_client_paths(platform, system_root, |path| disk.stat(path).is_ok()).ssh
        });
        let prompt = Arc::new(KeyPromptDeps {
            ssh_path: ssh_path.clone(),
            create_runner: ssh_runner(programs.clone()),
            environment: environment.clone(),
            disk: disk.clone(),
            temporary_directory,
            platform,
        });
        Self {
            ssh_path,
            install: ssh_install(environment.clone(), programs.clone()),
            capture_key_prompt: Some(Arc::new(move |args| {
                let prompt = prompt.clone();
                Box::pin(async move { capture_key_prompt(&args, &prompt).await })
            })),
        }
    }
}

/// `os.hostname()`
///
/// # Errors
/// When the system has no name for this computer.
pub fn system_host_name() -> Result<String> {
    whoami::hostname().map_err(|error| HostError::new(error.to_string()))
}

pub struct RemoteHostingDeps {
    pub platform: Platform,
    pub disk: Arc<dyn Disk>,
    pub clock: Clock,
    pub log: Log,
    pub reporter: Arc<dyn Reporter>,
    /// `PATHS.configDir`, the app's data folder.
    pub config_directory: String,
    /// This computer's name, which a host shows to another installation.
    pub label: String,
    pub ssh: SshPrograms,
    pub program: ReadHostProgram,
    /// Whether a host program that is missing may still arrive, because an update can be putting the files of an
    /// installed app in place. Without it nobody looks again until a person presses Reconnect.
    pub program_may_arrive: bool,
    pub rows: Arc<dyn HostRows>,
    pub projects: Arc<dyn HostedProjects>,
    /// `devPortRepository.listAll`. After each change of them, call [`PortForwardPlan::schedule`].
    pub leases: ListLeases,
    /// `sessionManager.remoteHostRequest`
    pub send: SendToLinks,
    /// `sessionManager.liveRemotePtys`
    pub live_sessions: LiveSessions,
    /// What the session manager knows of the terminals it has let go of.
    pub let_go: Arc<dyn LetGoTerminals>,
    pub events: Arc<dyn HostEvents>,
    /// The sessions an update of a host's program has to wait for. `None` never updates one.
    pub update_sessions: Option<Arc<dyn UpdateSessions>>,
    pub is_rename_onto_held_file: fn(&HostError) -> bool,
}

/// The app's version of the host's program. Every archive has the same one.
fn app_version(program: &ReadHostProgram) -> Option<String> {
    let first = program().assets.into_iter().next();
    first
        .map(|asset| asset.version)
        .filter(|version| !version.is_empty())
}

/// `remoteOfProjectPath`, over every project.
fn project_lookup(projects: Arc<dyn HostedProjects>, platform: Platform) -> RemoteProjectLookup {
    Arc::new(move |project_path| {
        let projects = projects.list_including_hidden()?;
        Ok(projects.into_iter().find_map(|project| {
            let remote = project.remote.flatten()?;
            is_same_path(&project.path, project_path, platform).then_some(remote)
        }))
    })
}

/// What a start on a host asks.
struct Launches {
    platform: Platform,
    config_directory: String,
    remote_of_project: RemoteProjectLookup,
    rows: Arc<dyn HostRows>,
    service: RemoteHostService,
    probe: Arc<SpawnAgentProbe>,
    removing: HeldHosts,
    updating: HeldHosts,
}

impl LaunchHosts for Launches {
    fn remote_of_project_path(&self, project_path: &str) -> Result<Option<ProjectRemote>> {
        (self.remote_of_project)(project_path)
    }

    fn host_info(&self, host_id: &str) -> Later<Result<HostInfo>> {
        let (service, host_id) = (self.service.clone(), host_id.to_owned());
        Box::pin(async move { service.host_info(&host_id).await })
    }

    fn files(&self, host_id: &str) -> Arc<dyn HostFiles> {
        Arc::new(access_of(&self.service, host_id))
    }

    /// `PATHS.remoteHomeMirror(hostId)`
    fn home_mirror(&self, host_id: &str) -> String {
        self.platform
            .join(&[&self.config_directory, "remote-homes", host_id])
    }

    fn probe_agent(&self, host_id: &str, cli_name: &str) -> Later<HostAgentProbe> {
        Box::pin(self.probe.probe(host_id, cli_name))
    }

    fn host_name(&self, host_id: &str) -> Result<Option<String>> {
        Ok(self.rows.get_by_id(host_id)?.map(|row| row.name))
    }

    fn is_host_removed(&self, host_id: &str) -> Result<bool> {
        if self.removing.contains(host_id) {
            return Ok(true);
        }
        let row = self.rows.get_by_id(host_id)?;
        let removed_at = row.and_then(|row| row.removed_at);
        Ok(removed_at.is_some_and(|removed_at| !removed_at.is_empty()))
    }

    fn is_host_updating(&self, host_id: &str) -> bool {
        self.updating.contains(host_id)
    }
}

/// What an update of a host's program asks of the host.
struct Updates {
    service: RemoteHostService,
    updating: HeldHosts,
}

impl UpdateHost for Updates {
    fn program_info(&self, host_id: &str) -> Later<Result<HostProgramInfo>> {
        program_info_of(&self.service, host_id)
    }

    fn snapshot(&self, host_id: &str) -> Later<Result<HelperSnapshot>> {
        self.service.snapshot(host_id)
    }

    fn run_command(
        &self,
        host_id: &str,
        request: HostCommandRequest,
    ) -> Later<Result<HostCommandResult>> {
        self.service.run_command(host_id, request)
    }

    fn supports(&self, host_id: &str, method: HelperMethod) -> bool {
        self.service.supports(host_id, method)
    }

    fn retire_if_idle(&self, host_id: &str, daemon_pid: i64) -> Later<Result<RetireIfIdleResult>> {
        self.service.retire_if_idle(host_id, daemon_pid)
    }

    fn hold_starts(&self, host_id: &str) -> Release {
        self.updating.hold(host_id)
    }
}

/// What is asked about a start that a host refused beside a live terminal.
struct Refusals {
    service: RemoteHostService,
    live_sessions: LiveSessions,
    let_go: Arc<dyn LetGoTerminals>,
    projects: Arc<dyn HostedProjects>,
    clock: Clock,
}

impl LiveRefusalHost for Refusals {
    fn snapshot(&self, host_id: &str) -> Later<Result<HelperSnapshot>> {
        self.service.snapshot(host_id)
    }

    fn held_here(&self, host_id: &str) -> HashSet<String> {
        let routes = (self.live_sessions)(host_id);
        routes
            .into_iter()
            .map(|route: RemoteSessionRoute| route.session_id)
            .collect()
    }

    fn let_go(&self) -> &dyn LetGoTerminals {
        &*self.let_go
    }

    fn now_ms(&self) -> i64 {
        i64::try_from((self.clock)()).unwrap_or(i64::MAX)
    }

    fn running_record_ids(&self, project_id: &str) -> Result<HashSet<String>> {
        let running = self.projects.running_remote_records(project_id)?;
        running.ok_or_else(|| HostError::new("the project's records are not open"))
    }

    fn hang_up(&self, terminals: HangUp) -> Later<Result<usize>> {
        let (service, let_go) = (self.service.clone(), self.let_go.clone());
        Box::pin(async move {
            let projects = HashSet::from([terminals.project_id]);
            let host_id = terminals.host_id.clone();
            let options = EndSessions {
                timeout: terminals.wait,
                keep: terminals.keep_session_ids,
                only: Some(terminals.session_ids),
                let_go: Some(Arc::new(move || {
                    let_go.let_go(&host_id).into_keys().collect()
                })),
                ..EndSessions::default()
            };
            service
                .end_sessions_left_running(&terminals.host_id, &projects, &options)
                .await
        })
    }
}

fn access_of(service: &RemoteHostService, host_id: &str) -> ServiceAccess {
    ServiceAccess {
        service: service.clone(),
        host_id: host_id.to_owned(),
    }
}

fn program_info_of(service: &RemoteHostService, host_id: &str) -> Later<Result<HostProgramInfo>> {
    let (service, host_id) = (service.clone(), host_id.to_owned());
    Box::pin(async move { service.program_info(&host_id).await })
}

/// Everything about hosts, for the rest of the app. It is made inside a tokio runtime.
pub struct RemoteHosting {
    pub rows: Arc<dyn HostRows>,
    pub service: RemoteHostService,
    pub relay: RemoteSessionRelay,
    pub status: HostStatusBook,
    /// `setPortForwardPlan`
    pub forwards: PortForwardPlan,
    /// `setRemoteLaunchResolver`
    pub launches: RemoteLaunchResolver,
    /// `setRemoteGitResolver`
    pub git: RemoteGitResolver,
    /// `setRemoteWorktreeResolver`
    pub worktrees: RemoteWorktreeResolver,
    /// `setRemoteProjectLookup` and `setHostAccessLookup`
    pub projects: ProjectHosts,
    /// `setLiveSpawnRefusalSettler`, for [`settle_live_refusal`](crate::sessions::live_spawn_refusal::settle_live_refusal).
    pub refusals: Arc<dyn LiveRefusalHost>,
    /// Runs a command on a host, for what asks one by itself.
    pub run_command: HostCommandRunner,
    connections: Arc<Connections>,
}

impl RemoteHosting {
    #[must_use]
    pub fn new(deps: RemoteHostingDeps) -> Self {
        let RemoteHostingDeps {
            platform,
            disk,
            clock,
            log,
            reporter,
            config_directory,
            label,
            ssh,
            program,
            program_may_arrive,
            rows,
            projects,
            leases,
            send,
            live_sessions,
            let_go,
            events,
            update_sessions,
            is_rename_onto_held_file,
        } = deps;
        let install_id = read_install_id(
            &*disk,
            platform,
            &config_directory,
            || Uuid::new_v4().to_string(),
            &*reporter,
            |line| log(line),
        );
        let service = RemoteHostService::new(RemoteHostServiceDeps {
            ssh_path: ssh.ssh_path,
            hosts: {
                let rows = rows.clone();
                Arc::new(move |host_id| rows.get_by_id(host_id))
            },
            send: send.clone(),
            program: program.clone(),
            install_id,
            label,
            install: ssh.install,
            live_sessions: live_sessions.clone(),
            capture_key_prompt: ssh.capture_key_prompt,
            clock: clock.clone(),
        });
        let relay = RemoteSessionRelay::new(RemoteSessionRelayDeps {
            files: Arc::new(service.clone()),
            disk: disk.clone(),
            platform,
            clock: clock.clone(),
            reporter: reporter.clone(),
            log: log.clone(),
            is_rename_onto_held_file,
        });
        let status = HostStatusBook::new(clock.clone(), DEFAULT_UNREACHABLE_AFTER, {
            let events = events.clone();
            Arc::new(move |host_id| events.host_changed(host_id))
        });
        let run_command: HostCommandRunner = {
            let service = service.clone();
            Arc::new(move |host_id, request| service.run_command(host_id, request))
        };
        let probe = Arc::new(SpawnAgentProbe::new(run_command.clone()));
        let (removing, updating) = (HeldHosts::default(), HeldHosts::default());
        let updater = update_sessions.map(|sessions| {
            let program = program.clone();
            ProgramUpdater::new(ProgramUpdaterDeps {
                host: Arc::new(Updates {
                    service: service.clone(),
                    updating: updating.clone(),
                }),
                sessions,
                app_version: Arc::new(move || app_version(&program)),
                reporter: reporter.clone(),
                log: log.clone(),
                clock: clock.clone(),
                timing: ProgramUpdateTiming::default(),
            })
        });
        let remote_of_project = project_lookup(projects.clone(), platform);
        let forwards = PortForwardPlan::new(PortForwardPlanDeps {
            leases,
            projects: {
                let projects = projects.clone();
                Arc::new(move || {
                    let listed = projects.list()?.into_iter().map(|project| ProjectHost {
                        project_id: project.id,
                        host_id: project.remote.flatten().map(|remote| remote.host_id),
                    });
                    Ok(listed.collect())
                })
            },
            send,
            log: log.clone(),
            reporter: reporter.clone(),
        });
        let command_access: CommandAccessOf = {
            let service = service.clone();
            Arc::new(move |host_id| Arc::new(access_of(&service, host_id)))
        };
        let access: HostAccessLookup = {
            let service = service.clone();
            Arc::new(move |host_id| {
                Some(Arc::new(access_of(&service, host_id)) as Arc<dyn HostAccess>)
            })
        };
        let launches = RemoteLaunchResolver {
            hosts: Arc::new(Launches {
                platform,
                config_directory,
                remote_of_project: remote_of_project.clone(),
                rows: rows.clone(),
                service: service.clone(),
                probe: probe.clone(),
                removing: removing.clone(),
                updating,
            }),
            platform,
        };
        let git = HostGitLookup {
            remote_projects: {
                let projects = projects.clone();
                Arc::new(move || {
                    let projects = projects.list_including_hidden()?.into_iter();
                    let on_hosts = projects.filter_map(|project| {
                        let remote = project.remote.flatten()?;
                        Some(RemoteProjectFolder {
                            path: project.path,
                            remote,
                        })
                    });
                    Ok(on_hosts.collect())
                })
            },
            access: command_access.clone(),
            platform,
        }
        .resolver();
        let worktrees = RemoteWorktreeResolver {
            remote_of_project: remote_of_project.clone(),
            access: command_access,
            disk,
            platform,
            log: log.clone(),
            reporter: reporter.clone(),
        };
        let connections = Arc::new(Connections {
            rows: rows.clone(),
            service: service.clone(),
            status: status.clone(),
            updater,
            forwards: forwards.clone(),
            probe,
            program,
            program_may_arrive,
            clock: clock.clone(),
            events,
            reporter,
            log,
            removing,
            first_connected: Default::default(),
            hellos: Default::default(),
            retries: Default::default(),
        });
        Self {
            rows,
            relay,
            status,
            forwards,
            launches,
            git,
            worktrees,
            projects: ProjectHosts {
                platform,
                remote_of_project,
                access,
            },
            refusals: Arc::new(Refusals {
                service: service.clone(),
                live_sessions,
                let_go,
                projects,
                clock,
            }),
            service,
            run_command,
            connections,
        }
    }

    /// The session manager's `remote-link`: what the link of a host says of itself. A drop is a state, and
    /// never the end of a session.
    pub fn note_link(&self, host_id: &str, state: RemoteLinkState, detail: Option<&str>) {
        self.connections.note_link(host_id, state, detail);
    }

    /// The session manager's `pty-host-restarted`: every link went with the process that held it, and each
    /// host is added again with the terminals this app holds there.
    pub fn links_were_lost(&self) {
        self.connections.links_were_lost();
    }

    /// Connects every host. One that is down is a state and no failure.
    ///
    /// # Errors
    /// When the hosts cannot be read.
    pub async fn connect_all(&self) -> Result<()> {
        self.connections.connect_all().await
    }

    /// Looks whether the host's program is older than this app's, and updates it between turns.
    pub fn consider_program_update(&self, host_id: &str) {
        self.connections.consider_program_update(host_id);
    }

    /// The host and the folder there of the project in this folder of this computer.
    ///
    /// # Errors
    /// When the projects cannot be read.
    pub fn remote_of_project_path(&self, project_path: &str) -> Result<Option<ProjectRemote>> {
        (self.projects.remote_of_project)(project_path)
    }

    /// Asks the host for an agent's CLI, each time anew.
    pub async fn probe_agent(&self, host_id: &str, cli_name: &str) -> HostAgentProbe {
        probe_agent_on_host(&self.run_command, host_id, cli_name).await
    }
}

impl AdminHosting for RemoteHosting {
    fn host_info(&self, host_id: &str) -> Later<Result<HostInfo>> {
        let (service, host_id) = (self.service.clone(), host_id.to_owned());
        Box::pin(async move { service.host_info(&host_id).await })
    }

    fn program_info(&self, host_id: &str) -> Later<Result<HostProgramInfo>> {
        program_info_of(&self.service, host_id)
    }

    fn path_presence(&self, host_id: &str, paths: Vec<String>) -> Later<Result<Vec<PathPresence>>> {
        self.service.path_presence(host_id, paths)
    }

    fn read_file(&self, host_id: &str, path: &str) -> Later<Result<ReadFileResult>> {
        self.service.read_file(host_id, path, None)
    }

    fn write_files(
        &self,
        host_id: &str,
        files: Vec<HostFileWrite>,
    ) -> Later<Result<HostWriteResult>> {
        self.service.write_files(host_id, files, None)
    }

    fn run_command(
        &self,
        host_id: &str,
        request: HostCommandRequest,
    ) -> Later<Result<HostCommandResult>> {
        self.service.run_command(host_id, request)
    }

    fn disconnect(&self, host_id: &str) -> Later<Result<()>> {
        self.service.disconnect(host_id)
    }

    fn connect_host(&self, host_id: &str) -> Later<()> {
        Box::pin(self.connections.connect_host(host_id))
    }

    fn expect_first_connect(&self, host_id: &str) {
        self.connections.expect_first_connect(host_id);
    }

    fn hold_starts(&self, host_id: &str) -> Release {
        self.connections.hold_starts(host_id)
    }
}
