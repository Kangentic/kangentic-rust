//! The computers that are reached over SSH: `createRemoteHosting` and `registerSshHostHandlers`.
//!
//! Only the test container has a hosting. A preview runs agents too, and reaches no other computer. Which project is on a host is a fact of
//! the database, and every core knows it. So nothing takes such a project for one of this computer: without a hosting
//! each question about it fails with "not connected".

mod absent;
mod answers;
mod relay;
pub mod rows;
mod takes_back;
mod updates;
mod worktrees;

use std::cell::{Cell, OnceCell};
use std::collections::HashSet;
use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use futures_util::FutureExt as _;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::shared::paths::is_same_path;
use kangentic_agent_core::agent_list::AgentList;
use kangentic_analytics::analytics::handled_report::ErrorReports;
use kangentic_artifact_viewer::bridge::messages::ssh;
use kangentic_automations::ChokepointReports;
use kangentic_boards_shared::outside::{Http, HttpRequest};
use kangentic_config::config::{HostTeamFile, HostTeamFiles, HostTeamRead, HostTeamWrite};
use kangentic_config::outside::Later as BoardLater;
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{DevPortRepository, RepositoryError, SessionRepository};
use kangentic_git_core::remote_git::RemoteGitResolver;
use kangentic_git_worktrees::Worktrees;
use kangentic_git_worktrees::remote_worktree::RemoteWorktreeResolver;
use kangentic_git_worktrees::worktrees::DirectoryMoves as _;
use kangentic_ipc_handlers::register_all::answers::connect_hosts;
use kangentic_ipc_handlers::register_all::messages::{Answering, Answers};
use kangentic_ipc_handlers::session_reconcile::SessionReconcile;
use kangentic_ipc_helpers::app::Failure;
use kangentic_ipc_helpers::program_update_sessions::{AppWork, ProgramUpdateSessions};
use kangentic_ipc_session_handlers::app_thread::{AppThread, AppThreadJobs, app_thread};
use kangentic_ipc_session_handlers::ssh_hosts::{
    AppHostProjects, HostProjects, remote_projects_root, remove_home_mirrors,
};
use kangentic_ipc_task_handlers::directory_move::FolderRenames;
use kangentic_ipc_task_handlers::projects::ProjectMessages;
use kangentic_pty_host::entry::system::ssh_programs;
use kangentic_pty_host::protocol::RemoteLinkState as SessionLink;
use kangentic_pty_host::request_errors::HostRequestError;
use kangentic_pty_sessions::events::{EventKind, ManagerEvent};
use kangentic_remote_hosts::disk::Disk;
use kangentic_remote_hosts::error::{HostError, Result};
use kangentic_remote_hosts::host_assets::{Download, DownloadAnswer, HostPrograms};
use kangentic_remote_hosts::host_file_sync::{HostFileSyncDeps, HostFileSyncs};
use kangentic_remote_hosts::host_git::{HostGitLookup, RemoteProjectFolder};
use kangentic_remote_hosts::host_transfer::{HostAccess, ProjectHosts, ServiceAccess};
use kangentic_remote_hosts::port_forward_plan::PortLease;
use kangentic_remote_hosts::remote_board_config::{
    HostTeamSnapshot, HostTeamWriteResult, RemoteTeamFileHost, host_team_file_path,
    read_host_team_file, write_host_team_file,
};
use kangentic_remote_hosts::remote_host_service::SendToLinks;
use kangentic_remote_hosts::remote_hosting::{
    HostEvents, HostedProjects, RemoteHosting, RemoteHostingDeps, SshPrograms, system_host_name,
};
use kangentic_remote_hosts::report::RemoteReporters;
use kangentic_remote_hosts::ssh_client::default_ssh_client_paths;
use kangentic_remote_hosts::ssh_host_admin::{SshHostAdmin, SshHostAdminDeps};
use kangentic_remote_hosts::ssh_setup::{SshSetup, run_program, system_user_name};
use kangentic_remote_link::Later;
use kangentic_remote_link::connection::system_clock;
use kangentic_remote_link::link::remote_link::RemoteLinkState;
use kangentic_shared_content::error_reporting::handled_error_copy::{CaughtError, ErrorCode};
use kangentic_shared_content::error_reporting::refusal::RefusalError;
use kangentic_shared_content::error_reporting::user_configuration_error::UserConfigurationError;
use kangentic_shared_types::{Project, ProjectRemote, ipc};
use kangentic_transition_engine::spawn_progress::SpawnProgress;
use tokio::runtime::Handle;
use tokio::sync::oneshot;

use crate::agent::tools::StartTried;
use crate::artifacts::design_agents::DesignAgentSide;
use crate::desk::Desk;
use crate::ipc::session_messages::{pauses, task_sessions};
use crate::outside::Log;
use crate::place::checkout_around;
use crate::projects::ProjectSide;
use crate::pty::command_terminals::CommandTerminalSide;
use crate::pty::live::LiveAgents;
use crate::pty::live_sessions::SessionsAfar;
use crate::pushes::Pushes;
use crate::remote::hosts::absent::NoHost;
use crate::remote::hosts::relay::{SessionRelay, SettleRefusals};
use crate::remote::hosts::rows::{HostTable, unreadable};
pub use crate::remote::hosts::takes_back::TakesBack;
use crate::remote::hosts::updates::{Restarts, UpdatesAfar, UpdatesOnDesk, live_remote_ptys};
use crate::shared::{AppProjects, OnTheDesk, Shared};
use crate::shipped::beside_this_program;
use kangentic_agent_core::transcripts::on_hosts::HostTranscripts;

/// A question about a project on a host, in a core that reaches none.
fn no_hosting() -> HostError {
    HostError::refusal("this project's host is not available")
}

fn app_is_gone() -> HostError {
    HostError::refusal("The app is closing.")
}

/// The error of a host, which a report tells from a refusal by its kind.
fn host_error(error: Failure) -> HostError {
    match error.downcast::<HostError>() {
        Ok(error) => *error,
        Err(error) if error.is::<RefusalError>() => HostError::refusal(error.to_string()),
        Err(error) if error.is::<UserConfigurationError>() => {
            HostError::user_configuration(error.to_string())
        }
        Err(error) => HostError::new(error.to_string()),
    }
}

/// What a report says of a host's error.
fn caught(error: &HostError) -> CaughtError {
    CaughtError {
        name: Some(error.name().to_owned()),
        message: error.message().to_owned(),
        code: error.code().map(|code| ErrorCode::Text(code.to_owned())),
        errno: error.error.errno,
        syscall: error.syscall.clone(),
        ..CaughtError::default()
    }
}

/// The hosts, for the parts that are made before the hosting is. A copy is the same one.
#[derive(Clone)]
pub struct HostsLater {
    projects: AppProjects,
    made: Arc<OnceLock<Made>>,
    /// The files that a start changes on a host.
    files: HostFileSyncs,
}

struct Made {
    hosting: Arc<RemoteHosting>,
    admin: Arc<SshHostAdmin>,
}

impl HostsLater {
    pub fn new(projects: AppProjects) -> Self {
        let made = Arc::<OnceLock<Made>>::default();
        let reports: Arc<dyn ErrorReports> = Arc::new(Log);
        let hosting = Arc::clone(&made);
        let files = HostFileSyncs::new(HostFileSyncDeps {
            files: Arc::new(move |host_id| match hosting.get() {
                Some(made) => Arc::new(ServiceAccess {
                    service: made.hosting.service.clone(),
                    host_id: host_id.to_owned(),
                }),
                None => Arc::new(NoHost),
            }),
            disk: Arc::new(SystemFiles),
            platform: Platform::current(),
            clock: system_clock(),
            log: Arc::new(|line| tracing::error!("{line}")),
            reporter: Arc::new(RemoteReporters::new(&reports)),
        });
        Self {
            projects,
            made,
            files,
        }
    }

    /// `None` in a core without agents.
    pub fn get(&self) -> Option<Arc<RemoteHosting>> {
        Some(Arc::clone(&self.made.get()?.hosting))
    }

    /// What adds a host, and a project on one.
    pub fn admin(&self) -> Option<Arc<SshHostAdmin>> {
        Some(Arc::clone(&self.made.get()?.admin))
    }

    pub fn files(&self) -> &HostFileSyncs {
        &self.files
    }

    fn all_projects(&self) -> Result<Vec<Project>> {
        read_projects(&self.projects, |rows| rows.list_including_hidden())
    }

    /// `remoteOfProjectPath`, over the hidden projects too.
    pub fn remote_of(&self, project_path: &str) -> Result<Option<ProjectRemote>> {
        let platform = Platform::current();
        Ok(self.all_projects()?.into_iter().find_map(|project| {
            let remote = project.remote.flatten()?;
            is_same_path(&project.path, project_path, platform).then_some(remote)
        }))
    }

    /// Which project is on which host, and the way to each.
    pub fn project_hosts(&self) -> ProjectHosts {
        let (lookup, access) = (self.clone(), self.clone());
        ProjectHosts {
            platform: Platform::current(),
            remote_of_project: Arc::new(move |path| lookup.remote_of(path)),
            access: Arc::new(move |host_id| {
                let access = access.access(host_id)?;
                Some(Arc::new(access) as Arc<dyn HostAccess>)
            }),
        }
    }

    pub fn access(&self, host_id: &str) -> Option<ServiceAccess> {
        Some(ServiceAccess {
            service: self.get()?.service.clone(),
            host_id: host_id.to_owned(),
        })
    }

    /// `setRemoteGitResolver`
    pub fn git(&self) -> RemoteGitResolver {
        let (projects, access) = (self.clone(), self.clone());
        HostGitLookup {
            remote_projects: Arc::new(move || {
                let projects = projects.all_projects()?.into_iter();
                let on_hosts = projects.filter_map(|project| {
                    Some(RemoteProjectFolder {
                        path: project.path,
                        remote: project.remote.flatten()?,
                    })
                });
                Ok(on_hosts.collect())
            }),
            access: Arc::new(move |host_id| match access.access(host_id) {
                Some(access) => Arc::new(access),
                None => Arc::new(NoHost),
            }),
            platform: Platform::current(),
        }
        .resolver()
    }

    /// `setRemoteWorktreeResolver`
    pub fn worktrees(&self) -> RemoteWorktreeResolver {
        worktrees::resolver(self.clone())
    }
}

fn read_projects(
    projects: &AppProjects,
    read: impl FnOnce(
        &kangentic_db_repositories::ProjectRepository<'_>,
    ) -> std::result::Result<Vec<Project>, RepositoryError>,
) -> Result<Vec<Project>> {
    projects
        .rows(read)
        .map_err(|error| HostError::new(error.to_string()))
}

/// `kangentic.json` of a project on a host.
impl HostTeamFiles for HostsLater {
    fn place_of(
        &self,
        project: &Path,
    ) -> std::result::Result<Option<HostTeamFile>, Box<CaughtError>> {
        let remote = self.remote_of(&project.to_string_lossy());
        let remote = remote.map_err(|error| Box::new(caught(&error)))?;
        Ok(remote.map(|remote| HostTeamFile {
            file: host_team_file_path(&remote.path),
            host_id: remote.host_id,
        }))
    }

    fn read(&self, place: &HostTeamFile) -> BoardLater<HostTeamRead> {
        let (hosting, place) = (self.get(), place.clone());
        Box::pin(async move {
            let service = hosting
                .as_ref()
                .map(|hosting| &hosting.service as &dyn RemoteTeamFileHost);
            match read_host_team_file(service, &place.host_id, &place.file).await {
                HostTeamSnapshot::Missing => HostTeamRead::Missing,
                HostTeamSnapshot::Present(content) => HostTeamRead::Present(content),
                HostTeamSnapshot::TooLarge => HostTeamRead::TooLarge,
                HostTeamSnapshot::Unreachable(error) => {
                    HostTeamRead::Unreachable(error.map(|error| caught(&error)))
                }
            }
        })
    }

    fn write(
        &self,
        place: &HostTeamFile,
        content: String,
        expected: Option<String>,
    ) -> BoardLater<HostTeamWrite> {
        let (hosting, place) = (self.get(), place.clone());
        Box::pin(async move {
            let service = hosting
                .as_ref()
                .map(|hosting| &hosting.service as &dyn RemoteTeamFileHost);
            let writing = write_host_team_file(
                service,
                &place.host_id,
                &place.file,
                &content,
                expected.as_deref(),
            );
            match writing.await {
                HostTeamWriteResult::Written => HostTeamWrite::Written,
                HostTeamWriteResult::Conflict => HostTeamWrite::Conflict,
                HostTeamWriteResult::Error(error) => {
                    HostTeamWrite::Failed(error.map(|error| caught(&error)))
                }
            }
        })
    }
}

/// The projects as the hosting asks for them.
struct ProjectsOnHosts(AppProjects);

impl HostedProjects for ProjectsOnHosts {
    fn list(&self) -> Result<Vec<Project>> {
        read_projects(&self.0, |projects| projects.list())
    }

    fn list_including_hidden(&self) -> Result<Vec<Project>> {
        read_projects(&self.0, |projects| projects.list_including_hidden())
    }

    fn running_remote_records(&self, project_id: &str) -> Result<Option<HashSet<String>>> {
        let database = self.0.databases.existing_project(project_id);
        let Some(connection) = database.map_err(|error| unreadable(error.into()))? else {
            return Ok(None);
        };
        let running = SessionRepository::new(&connection, &SystemStamps).get_running_remote();
        let running = running.map_err(unreadable)?;
        Ok(Some(running.into_iter().map(|record| record.id).collect()))
    }
}

/// A part of the desk that the hosts ask, and that is made after them.
struct MadeLater<App> {
    app: AppThread<App>,
    jobs: Cell<Option<AppThreadJobs<App>>>,
    made: OnceCell<Rc<App>>,
}

impl<App: 'static> MadeLater<App> {
    fn new() -> Self {
        let (app, jobs) = app_thread();
        Self {
            app,
            jobs: Cell::new(Some(jobs)),
            made: OnceCell::new(),
        }
    }

    fn is_made(&self, app: Rc<App>) {
        if let Some(jobs) = self.jobs.take() {
            tokio::task::spawn_local(jobs.serve(&app));
        }
        // The jobs are there once, and so is this.
        let _ = self.made.set(app);
    }
}

/// What the hosts tell the app.
struct Events {
    pushes: Pushes,
    agents: AgentList,
    projects: AppThread<ProjectMessages>,
}

impl Events {
    fn recover(
        &self,
        host_id: &str,
        recover: impl AsyncFnOnce(&ProjectMessages, &str) + Send + 'static,
    ) -> Later<()> {
        let (tell, told) = oneshot::channel();
        let host_id = host_id.to_owned();
        self.projects.tell(move |projects| {
            let projects = Rc::clone(projects);
            tokio::task::spawn_local(async move {
                recover(&projects, &host_id).await;
                // Whoever waits may be gone.
                let _ = tell.send(());
            });
        });
        // It is let go of when the desk is gone, and then nothing is left to recover.
        Box::pin(told.map(|_| ()))
    }
}

impl HostEvents for Events {
    fn host_changed(&self, _: &str) {
        self.pushes.send_on(ipc::SSH_HOSTS_CHANGED, &[]);
    }

    fn agents_may_differ(&self, host_id: &str) {
        self.agents.invalidate_host(host_id);
    }

    fn first_connected(&self, host_id: &str) -> Later<()> {
        self.recover(host_id, async |projects, host_id| {
            projects.recover_on_host(host_id).await;
        })
    }

    fn reconnected(&self, host_id: &str) -> Later<()> {
        self.recover(host_id, async |projects, host_id| {
            if let Err(error) = projects.recover_terminals_on_host(host_id).await {
                tracing::error!("[remote] taking the terminals of a host back failed: {error}");
            }
        })
    }
}

/// `sessionManager.remoteHostRequest`
fn requests(sessions: SessionsAfar) -> SendToLinks {
    Arc::new(move |request| {
        let (answer, answered) = oneshot::channel();
        sessions.0.tell(move |manager| {
            let asked = manager.remote_host_request(request);
            tokio::task::spawn_local(async move {
                // Whoever asked may be gone.
                let _ = answer.send(asked.await);
            });
        });
        Box::pin(async move {
            match answered.await {
                Err(_) => Err(app_is_gone()),
                Ok(Ok(value)) => Ok(value),
                Ok(Err(HostRequestError::Refused(error))) => Err(error.into()),
                Ok(Err(error)) => Err(HostError::named(error.name(), error.to_string())),
            }
        })
    })
}

/// `fetch` of an archive of the host's program.
fn download(http: Arc<dyn Http>) -> Download {
    Arc::new(move |url, limit: Duration| {
        let (http, url) = (Arc::clone(&http), url.to_owned());
        Box::pin(async move {
            let failed = |error: String| HostError::new(error);
            let until = tokio::time::Instant::now() + limit;
            let late =
                || HostError::named("TimeoutError", "The operation was aborted due to timeout");
            let sent = tokio::time::timeout_at(until, http.send(HttpRequest::get(url)));
            let answer = sent.await.map_err(|_| late())?;
            let mut answer = answer.map_err(|error| failed(error.to_string()))?;
            let status = answer.status;
            let body: Later<Result<Vec<u8>>> = Box::pin(async move {
                let mut bytes = Vec::new();
                loop {
                    let chunk = tokio::time::timeout_at(until, answer.body.chunk()).await;
                    match chunk.map_err(|_| late())? {
                        Ok(Some(chunk)) => bytes.extend(chunk),
                        Ok(None) => return Ok(bytes),
                        Err(error) => return Err(HostError::new(error.to_string())),
                    }
                }
            });
            Ok(DownloadAnswer { status, body })
        })
    })
}

/// Where this build has the program for a host: beside an installed app, and in `dist/host` of a checkout.
fn programs_folder() -> String {
    let beside = beside_this_program().unwrap_or_default();
    let installed = beside.join("host");
    let checkout = std::env::current_exe()
        .ok()
        .and_then(|program| checkout_around(&program));
    let folder = match checkout {
        Some(checkout) if !installed.is_dir() => checkout.join("dist").join("host"),
        _ => installed,
    };
    folder.to_string_lossy().into_owned()
}

fn link_state(state: SessionLink) -> RemoteLinkState {
    match state {
        SessionLink::Connecting => RemoteLinkState::Connecting,
        SessionLink::Connected => RemoteLinkState::Connected,
        SessionLink::Reconnecting => RemoteLinkState::Reconnecting,
        SessionLink::Stopped => RemoteLinkState::Stopped,
    }
}

/// The hosting, and the parts of the desk it asks.
pub struct HostSide {
    pub hosting: Arc<RemoteHosting>,
    pub admin: Arc<SshHostAdmin>,
    of_hosts: MadeLater<HostProjects>,
    projects: MadeLater<ProjectMessages>,
    updates: MadeLater<UpdatesOnDesk>,
    runtime: Handle,
    reports: Rc<ChokepointReports>,
}

/// What [`HostSide`] is made of.
pub struct HostsFrom<'a> {
    pub live: &'a LiveAgents,
    pub agents: &'a AgentList,
    pub transcripts: &'a Arc<HostTranscripts>,
    pub worktrees: &'a Worktrees,
    /// The app's one, because making another reads the certificates of the computer again.
    pub http: &'a Arc<dyn Http>,
    pub reports: &'a Rc<ChokepointReports>,
}

/// The parts of the desk that a host asks, once they are made.
pub struct PartsForHosts<'a> {
    pub live: &'a LiveAgents,
    pub reconcile: &'a SessionReconcile,
    pub projects: &'a ProjectSide,
    pub terminals: &'a CommandTerminalSide,
    pub designs: &'a DesignAgentSide,
    pub progress: &'a Rc<SpawnProgress>,
}

impl HostSide {
    /// Reads the id of this installation, and looks where `ssh` is. Nothing is asked of a host.
    pub fn new(desk: &Desk, from: &HostsFrom<'_>) -> crate::desk::Result<Rc<Self>> {
        let _inside = desk.runtime.enter();
        let platform = Platform::current();
        let paths = desk.databases.paths();
        let config_directory = paths.config_dir().to_string_lossy().into_owned();
        let temporary_directory = std::env::temp_dir().to_string_lossy().into_owned();
        let (starter, environment) = ssh_programs();
        let disk: Arc<dyn Disk> = Arc::new(SystemFiles);
        let reports: Arc<dyn ErrorReports> = Arc::new(Log);
        let reporter = Arc::new(RemoteReporters::new(&reports));
        let log: kangentic_remote_hosts::Log = Arc::new(|line| tracing::info!("{line}"));
        let sessions = from.live.afar.clone();
        let projects = AppProjects::new(desk);
        let rows = Arc::new(HostTable(projects.clone()));
        let programs = HostPrograms::new(
            Arc::clone(&disk),
            platform,
            Some(platform.join(&[&config_directory, "host-assets"])),
            download(Arc::clone(from.http)),
        );
        let folder = programs_folder();
        let (of_hosts, of_projects, updates) =
            (MadeLater::new(), MadeLater::new(), MadeLater::new());
        let hosting = Arc::new(RemoteHosting::new(RemoteHostingDeps {
            platform,
            disk: Arc::clone(&disk),
            clock: system_clock(),
            log: Arc::clone(&log),
            reporter: reporter.clone(),
            config_directory: config_directory.clone(),
            label: system_host_name().unwrap_or_default(),
            ssh: SshPrograms::of_this_computer(
                None,
                platform,
                &environment,
                &starter,
                &disk,
                temporary_directory.clone(),
            ),
            assets: Arc::new(move || {
                let found = programs.read(&folder, env!("CARGO_PKG_VERSION"));
                if let Some(problem) = found.problem {
                    tracing::warn!("[remote] {problem}");
                }
                found.assets
            }),
            rows: rows.clone(),
            projects: Arc::new(ProjectsOnHosts(projects.clone())),
            leases: leases(projects),
            send: requests(sessions.clone()),
            live_sessions: {
                let sessions = sessions.clone();
                Arc::new(move |host_id| live_remote_ptys(&sessions, host_id))
            },
            events: Arc::new(Events {
                pushes: desk.pushes.clone(),
                agents: from.agents.clone(),
                projects: of_projects.app.clone(),
            }),
            update_sessions: Some(Arc::new(UpdatesAfar {
                desk: updates.app.clone(),
                sessions,
            })),
            is_rename_onto_held_file: |error| {
                cfg!(windows)
                    && error.syscall.as_deref() == Some("rename")
                    && matches!(error.code(), Some("EPERM" | "EACCES" | "EBUSY"))
            },
        }));
        let variables = environment();
        let root = variables
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("SystemRoot"));
        let clients =
            default_ssh_client_paths(platform, root.map(|(_, value)| value.as_str()), |path| {
                disk.stat(path).is_ok()
            });
        let removing = from.worktrees.clone();
        let admin = SshHostAdmin::new(SshHostAdminDeps {
            rows,
            hosting: hosting.clone(),
            status: hosting.status.clone(),
            projects: Arc::new(AppHostProjects {
                app: of_hosts.app.clone(),
                paths: paths.clone(),
                stamps: Arc::new(SystemStamps),
                remove_mirror: remove_home_mirrors(from.worktrees.clone()),
            }),
            setup: SshSetup {
                ssh_path: clients.ssh,
                ssh_keygen_path: clients.ssh_keygen,
                ssh_options: Vec::new(),
                run: run_program(starter),
                disk,
                environment,
                user_name: system_user_name(),
                config_directory,
                temporary_directory,
                // As `os.homedir()`: the variable, and without one what the system knows of the user.
                home_directory: std::env::home_dir()
                    .map_or_else(String::new, |home| home.to_string_lossy().into_owned()),
                platform,
            },
            rename_folder: Arc::new(|from, to| {
                Box::pin(rename_folder(from.to_owned(), to.to_owned()))
            }),
            remove_folder: Arc::new(move |folder| {
                let (worktrees, folder) = (removing.clone(), folder.to_owned());
                Box::pin(async move {
                    let removed = worktrees.remove_folder_within_budget(&folder, None).await;
                    removed.map_err(|error| HostError::new(error.to_string()))
                })
            }),
            remote_projects_root: remote_projects_root(paths),
            app_version: Some(env!("CARGO_PKG_VERSION").to_owned()),
            reporter,
            log,
        });
        let admin = Arc::new(admin);
        // The desk has one hosting.
        let _ = desk.hosts.made.set(Made {
            hosting: Arc::clone(&hosting),
            admin: Arc::clone(&admin),
        });
        let side = Rc::new(Self {
            hosting,
            admin,
            of_hosts,
            projects: of_projects,
            updates,
            runtime: desk.runtime.clone(),
            reports: Rc::clone(from.reports),
        });
        side.connect_sessions(from);
        let (forwards, runtime) = (side.hosting.forwards.clone(), desk.runtime.clone());
        desk.dev_ports.on_change(move || {
            let _inside = runtime.enter();
            forwards.schedule();
            Ok(())
        });
        Ok(side)
    }

    /// `setRemoteSessionRelay`, `setLiveSpawnRefusalSettler` and what the links say of themselves.
    fn connect_sessions(&self, from: &HostsFrom<'_>) {
        let manager = &from.live.side.manager;
        manager.set_relay(Rc::new(SessionRelay {
            relay: self.hosting.relay.clone(),
            transcripts: Arc::clone(from.transcripts),
            runtime: self.runtime.clone(),
            heard: std::cell::RefCell::default(),
        }));
        manager.set_refusal_settler(Rc::new(SettleRefusals(Arc::clone(&self.hosting.refusals))));
        let (hosting, runtime) = (Arc::clone(&self.hosting), self.runtime.clone());
        let links = manager.events().on(EventKind::RemoteLink, move |event| {
            if let ManagerEvent::RemoteLink {
                host_id,
                state,
                detail,
            } = event
            {
                let _inside = runtime.enter();
                hosting.note_link(host_id, link_state(*state), detail.as_deref());
            }
        });
        let (hosting, runtime) = (Arc::clone(&self.hosting), self.runtime.clone());
        let restarts = manager.events().on(EventKind::HostRestarted, move |_| {
            let _inside = runtime.enter();
            hosting.links_were_lost();
        });
        // Both hear for as long as the sessions are there.
        std::mem::forget((links, restarts));
    }

    /// `remoteSessionRelay.dispose()`
    pub fn ending(&self) -> impl FnOnce() + 'static {
        let (hosting, runtime) = (Arc::clone(&self.hosting), self.runtime.clone());
        move || {
            let _inside = runtime.enter();
            hosting.relay.dispose();
        }
    }

    /// Gives the hosts what is made after them.
    pub fn parts_are_made(&self, shared: &Shared, made: &PartsForHosts<'_>) {
        let messages = &made.projects.messages;
        self.of_hosts.is_made(Rc::clone(&made.projects.of_hosts));
        self.projects.is_made(Rc::clone(messages));
        let tasks = task_sessions(shared, made.reconcile);
        self.updates
            .is_made(Rc::new(UpdatesOnDesk::new(ProgramUpdateSessions {
                sessions: made.live.sessions.clone(),
                work: Rc::new(AppWork {
                    held: Rc::clone(&shared.messaging.held),
                    passes: Rc::clone(&shared.messaging.passes),
                    keystrokes: Rc::clone(&made.live.typing.scheduler),
                    starts: Rc::clone(made.progress),
                    workflows: Rc::new(shared.workflows.clone()),
                }),
                restarts: Rc::new(Restarts {
                    pauses: Rc::new(pauses(shared, made.live, tasks)),
                    terminals: Rc::clone(&made.terminals.terminals),
                    design_agents: Arc::clone(&made.designs.agents),
                    projects: Rc::clone(messages),
                }),
            })));
    }

    /// Connects every host, once the start of the tool server was tried. An agent on a host is not looked for on this
    /// computer, where the other starts wait for the server.
    pub fn connect(&self, tools_tried: StartTried) -> impl FnOnce() + 'static {
        let (hosting, runtime) = (Arc::clone(&self.hosting), self.runtime.clone());
        let reports = Rc::clone(&self.reports);
        move || {
            use kangentic_workflows::agent_app::Background as _;
            OnTheDesk.spawn(Box::pin(async move {
                tools_tried.wait().await;
                // The hosting starts timers of its own, so it goes on in the runtime.
                let connecting = runtime.spawn(async move { hosting.connect_all().await });
                let connected = async { connecting.await.unwrap_or_else(|_| Err(app_is_gone())) };
                connect_hosts(connected, &*reports).await;
            }));
        }
    }

    /// Work of the admin, in a task of its own: a page that goes away must not stop it halfway.
    fn ask<Answer: Send + 'static, Work>(
        &self,
        work: impl FnOnce(Arc<SshHostAdmin>) -> Work,
    ) -> Answering<Answer>
    where
        Work: Future<Output = Result<Answer>> + Send + 'static,
    {
        let working = self.runtime.spawn(work(Arc::clone(&self.admin)));
        Box::pin(async move {
            let answer = working.await.unwrap_or_else(|_| Err(app_is_gone()));
            answer.map_err(Failure::from)
        })
    }
}

/// Moves the keys of a host. Whoever asks tells by the code whether there was a folder to move.
async fn rename_folder(from: String, to: String) -> Result<()> {
    let renames = FolderRenames {
        disk: Arc::new(SystemFiles),
    };
    let renamed = renames.rename_with_retry(&from, &to).await;
    renamed.map_err(|error| {
        let mut failed = HostError::new(error.to_string());
        failed.error.code = Some(error.code().to_owned());
        failed
    })
}

/// `devPortRepository.listAll`
fn leases(projects: AppProjects) -> kangentic_remote_hosts::port_forward_plan::ListLeases {
    Arc::new(move || {
        let database = projects.databases.global_when_needed();
        let ports =
            DevPortRepository::new(&database, &SystemStamps, &projects.dev_ports, &Log).list_all();
        let leases = ports.into_iter().filter_map(|lease| {
            Some(PortLease {
                port: u16::try_from(lease.port.as_i64()?).ok()?,
                project_id: lease.project_id,
            })
        });
        Ok(leases.collect())
    })
}

/// `registerSshHostHandlers`
pub fn answer(to: &mut impl Answers, side: &Rc<HostSide>) {
    let of = Rc::clone(side);
    to.answer(move |_, asked: ssh::DetectClient| {
        let refresh = asked.options.and_then(|options| options.refresh) == Some(true);
        of.ask(move |admin| async move { Ok(admin.detect_client(refresh).await) })
    });
    let of = Rc::clone(side);
    to.answer(move |_, _: ssh::ListHosts| of.ask(|admin| async move { admin.list_hosts() }));
    let of = Rc::clone(side);
    to.answer(move |_, asked: ssh::ProbeHostKey| {
        of.ask(|admin| async move { admin.probe_host_key(&asked.destination).await })
    });
    let of = Rc::clone(side);
    to.answer(move |_, _: ssh::ListConfigHosts| {
        of.ask(|admin| async move { Ok(admin.list_config_hosts().await) })
    });
    let of = Rc::clone(side);
    to.answer(move |_, asked: ssh::AddHost| {
        of.ask(|admin| async move { admin.add_host(&asked.input).await })
    });
    let of = Rc::clone(side);
    to.answer(move |_, asked: ssh::RemoveHost| {
        of.ask(|admin| async move { admin.remove_host(&asked.host_id).await })
    });
    let of = Rc::clone(side);
    to.answer(move |_, asked: ssh::ClearHostData| {
        of.ask(|admin| async move { admin.clear_host_data(&asked.host_id).await })
    });
    let of = Rc::clone(side);
    to.answer(move |_, asked: ssh::UpdateHost| {
        of.ask(|admin| async move { admin.update_host(&asked.host_id, &asked.input).await })
    });
    let of = Rc::clone(side);
    to.answer(move |_, asked: ssh::ReconnectHost| {
        of.ask(|admin| async move { admin.reconnect_host(&asked.host_id).await })
    });
    let of = Rc::clone(side);
    to.answer(move |_, asked: ssh::HostProgram| {
        of.ask(|admin| async move { admin.host_program(&asked.host_id).await })
    });
    let of = Rc::clone(side);
    to.answer(move |_, asked: ssh::CheckKeyFile| {
        of.ask(|admin| async move { admin.check_key_file(&asked.key_file_path).await })
    });
    let of = Rc::clone(side);
    to.answer(move |_, asked: ssh::ProbeChangedKey| {
        of.ask(|admin| async move { admin.probe_changed_host_key(&asked.host_id).await })
    });
    let of = Rc::clone(side);
    to.answer(move |_, asked: ssh::TrustNewKey| {
        of.ask(|admin| async move {
            let shown = &asked.shown_fingerprint;
            admin.trust_new_host_key(&asked.host_id, shown).await
        })
    });
    let of = Rc::clone(side);
    to.answer(move |_, asked: ssh::ProbeRemoteFolder| {
        of.ask(|admin| async move {
            let folder = &asked.folder_path;
            admin.probe_remote_folder(&asked.host_id, folder).await
        })
    });
    let of = Rc::clone(side);
    to.answer(move |_, asked: ssh::ListDirectories| {
        of.ask(|admin| async move {
            let directory = &asked.directory_path;
            admin.list_directories(&asked.host_id, directory).await
        })
    });
}

#[cfg(test)]
mod tests {
    use async_trait::async_trait;
    use kangentic_boards_shared::error::NetworkFailure;
    use kangentic_boards_shared::outside::{HttpBody, HttpResponse};

    use super::*;

    #[test]
    fn an_error_of_the_app_keeps_its_kind_on_the_way_to_a_host() {
        let own = HostError::named("HelperGoneError", "it is gone");
        assert_eq!(host_error(own.clone().into()), own);
        let refusal = host_error(RefusalError::new("not now").into());
        assert_eq!(refusal, HostError::refusal("not now"));
        let setup = host_error(UserConfigurationError::new("no key").into());
        assert_eq!(setup, HostError::user_configuration("no key"));
        let other = host_error("it broke".into());
        assert_eq!(other, HostError::new("it broke"));
    }

    #[test]
    fn a_report_says_which_error_of_a_host_it_was() {
        let told = caught(&HostError::named("HelperGoneError", "it is gone"));
        assert_eq!(told.name.as_deref(), Some("HelperGoneError"));
        assert_eq!(told.message, "it is gone");
    }

    #[test]
    fn a_link_of_the_sessions_stands_as_the_hosts_name_it() {
        let states = [
            (SessionLink::Connecting, "connecting"),
            (SessionLink::Connected, "connected"),
            (SessionLink::Reconnecting, "reconnecting"),
            (SessionLink::Stopped, "stopped"),
        ];
        for (state, name) in states {
            assert_eq!(link_state(state).as_str(), name);
        }
    }

    /// Answers with these pieces. Without any it never answers.
    struct Server(Vec<&'static str>);

    #[async_trait]
    impl Http for Server {
        async fn send(&self, _: HttpRequest) -> std::result::Result<HttpResponse, NetworkFailure> {
            if self.0.is_empty() {
                std::future::pending::<()>().await;
            }
            Ok(HttpResponse {
                status: 206,
                headers: Vec::new(),
                body: Box::new(Pieces(self.0.clone())),
            })
        }
    }

    /// The body breaks off at a piece without text.
    struct Pieces(Vec<&'static str>);

    #[async_trait]
    impl HttpBody for Pieces {
        async fn chunk(&mut self) -> std::result::Result<Option<Vec<u8>>, NetworkFailure> {
            if self.0.is_empty() {
                return Ok(None);
            }
            match self.0.remove(0) {
                "" => Err(NetworkFailure::Failed { code: None }),
                piece => Ok(Some(piece.as_bytes().to_vec())),
            }
        }
    }

    /// A host without keys of the app has no folder, and gets its new sign-in all the same.
    #[tokio::test]
    async fn a_host_without_a_folder_of_keys_is_told_from_one_whose_folder_cannot_move() {
        let folder = tempfile::tempdir().unwrap();
        let at = |name: &str| folder.path().join(name).display().to_string();
        let failed = rename_folder(at("keys"), at("aside")).await.unwrap_err();
        assert_eq!(failed.code(), Some("ENOENT"));
        std::fs::create_dir(at("keys")).unwrap();
        rename_folder(at("keys"), at("aside")).await.unwrap();
        assert!(folder.path().join("aside").is_dir());
        let failed = rename_folder(at("aside"), at("aside/in")).await;
        assert_ne!(failed.unwrap_err().code(), Some("ENOENT"));
    }

    /// The program of a host comes whole or not at all, and a server that says nothing holds nobody.
    // runs-here: the server is made up in this test
    #[tokio::test(start_paused = true)]
    async fn the_program_of_a_host_is_downloaded_whole_or_fails() {
        let get = |pieces: Vec<&'static str>| {
            let download = download(Arc::new(Server(pieces)));
            download("https://example.com/host.tar.gz", Duration::from_secs(60))
        };
        let answer = get(vec!["one ", "two"]).await.unwrap();
        assert_eq!(answer.status, 206);
        assert_eq!(answer.body.await.unwrap(), b"one two");
        let broken = get(vec!["one ", ""]).await.unwrap();
        assert_eq!(broken.body.await, Err(HostError::new("fetch failed")));
        let late = get(Vec::new()).await.err().unwrap();
        assert_eq!(late.name(), "TimeoutError");
    }
}
