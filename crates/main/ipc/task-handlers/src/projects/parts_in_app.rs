//! What a project that opens starts in the app, and the hosts, as the crates below have them.

use std::collections::HashSet;
use std::fmt;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_launch::disk::Disk;
use kangentic_analytics::analytics::umami::{PropValue, UmamiProps};
use kangentic_analytics::analytics::usage::UsageEvents;
use kangentic_config::config::{ConfigManager, RuntimeSettings, apply_runtime_config};
use kangentic_config::databases::Databases;
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{DevPortListeners, FailureLog, SshHostRepository};
use kangentic_git_worktrees::git::git_fetch_scheduler::GitFetchScheduler;
use kangentic_ipc_task_lifecycle::projects::project_setup::ensure_local_ignores;
use kangentic_pr::refresh_scheduler::PrRefreshScheduler;
use kangentic_remote_hosts::hosting::remote_host_service::EndSessions;
use kangentic_remote_hosts::hosting::remote_hosting::RemoteHosting;
use kangentic_remote_hosts::ssh::ssh_host_admin::{AdminHosting, SshHostAdmin};
use kangentic_remote_link::protocol::messages::HelperSessionRecord;
use kangentic_retrieval_index::retrieval_service::RetrievalService;
use kangentic_shared_types::{Number, Project, ProjectFolderLeft, SshHostConnectionState};

use super::{BoardSnapshot, OpenedProjectParts, ProjectHosts};
use crate::app::Failure;

/// `trackBootWork`: runs the work, and the launch has not settled before it is over.
pub type BootWork = Rc<dyn Fn(LocalBoxFuture<'static, ()>)>;

/// The real [`OpenedProjectParts`].
#[derive(Clone)]
pub struct AppOpenedParts {
    pub disk: Arc<dyn Disk>,
    pub platform: Platform,
    /// The parts of the app that keep a setting for themselves.
    pub runtime: Rc<dyn RuntimeSettings>,
    pub settings: ConfigManager,
    pub pull_requests: PrRefreshScheduler,
    pub fetches: GitFetchScheduler,
    pub index: Arc<RetrievalService>,
    pub usage: Arc<dyn UsageEvents>,
    pub boot_work: BootWork,
    /// Hears of a failure that nothing catches.
    pub uncaught: Rc<dyn Fn(&Failure)>,
}

fn count(number: usize) -> PropValue {
    Number::from(u32::try_from(number).unwrap_or(u32::MAX)).into()
}

impl OpenedProjectParts for AppOpenedParts {
    fn ensure_local_ignores(&self, project_path: &str) -> LocalBoxFuture<'static, ()> {
        let (disk, platform, folder) = (self.disk.clone(), self.platform, project_path.to_owned());
        let writing =
            tokio::task::spawn_blocking(move || ensure_local_ignores(&*disk, platform, &folder));
        Box::pin(async move {
            if let Err(error) = writing.await {
                tracing::warn!("[PROJECT_OPEN] Could not write the local ignores: {error}");
            }
        })
    }

    fn apply_runtime_config(&self, project_path: &str) {
        apply_runtime_config(
            &*self.runtime,
            &self.settings,
            Some(Path::new(project_path)),
        );
    }

    fn start_pull_request_refresh(&self, project: &Project) {
        self.pull_requests.start_for_project(project);
    }

    fn start_fetches(&self, project: &Project) {
        self.fetches.start_for_project(project);
    }

    fn start_index(&self, project: &Project) {
        // The project's database is opened right after this call, by a task of this thread. The original starts both on
        // one thread, so its index never sees a database that is not made yet. This one has threads of its own.
        let (index, project) = (Arc::clone(&self.index), project.clone());
        tokio::task::spawn_local(async move {
            tokio::task::yield_now().await;
            index.start_for_project(&project);
        });
    }

    fn run_boot_work(&self, work: LocalBoxFuture<'static, ()>) {
        (self.boot_work)(work);
    }

    fn uncaught(&self, error: &Failure) {
        (self.uncaught)(error);
    }

    fn count_board(&self, snapshot: &BoardSnapshot) {
        let props = UmamiProps::from([
            ("columns".to_owned(), count(snapshot.columns)),
            ("customColumns".to_owned(), snapshot.custom_columns.into()),
            ("taskBucket".to_owned(), snapshot.task_bucket.into()),
            ("profiles".to_owned(), count(snapshot.profiles)),
        ]);
        self.usage.track_event("board_snapshot", Some(props));
    }
}

/// The real [`ProjectHosts`].
#[derive(Clone)]
pub struct AppHosts {
    pub hosting: Arc<RemoteHosting>,
    /// `None` when this app cannot set up hosts.
    pub admin: Option<Arc<SshHostAdmin>>,
    pub databases: Arc<Databases>,
    pub dev_ports: Arc<DevPortListeners>,
    pub failure_log: Arc<dyn FailureLog>,
}

impl ProjectHosts for AppHosts {
    fn is_connected(&self, host_id: &str) -> bool {
        let status = self.hosting.status.get(host_id);
        status.is_some_and(|status| status.state == SshHostConnectionState::Connected)
    }

    fn snapshot(
        &self,
        host_id: &str,
    ) -> LocalBoxFuture<'static, Result<Vec<HelperSessionRecord>, Failure>> {
        let asking = self.hosting.service.snapshot(host_id);
        Box::pin(async move { Ok(asking.await?.sessions) })
    }

    fn consider_program_update(&self, host_id: &str) {
        self.hosting.consider_program_update(host_id);
    }

    fn expect_first_connect(&self, host_id: &str) {
        AdminHosting::expect_first_connect(&*self.hosting, host_id);
    }

    fn is_reveal_pending(&self, host_id: &str) -> Result<bool, Failure> {
        let host = self.hosting.rows.get_by_id(host_id)?;
        Ok(host.is_some_and(|host| host.reveal_pending))
    }

    fn clear_reveal_pending(&self, host_id: &str) -> Result<(), Failure> {
        let database = self.databases.global_when_needed();
        let hosts = SshHostRepository::new(
            &database,
            &SystemStamps,
            &self.dev_ports,
            &*self.failure_log,
        );
        Ok(hosts.clear_reveal_pending(host_id)?)
    }

    fn end_sessions_left_running(
        &self,
        host_id: &str,
        project_ids: HashSet<String>,
        keep_session_ids: HashSet<String>,
    ) -> LocalBoxFuture<'static, Result<usize, Failure>> {
        let (service, host_id) = (self.hosting.service.clone(), host_id.to_owned());
        Box::pin(async move {
            let options = EndSessions {
                keep: keep_session_ids,
                ..EndSessions::default()
            };
            let ending = service.end_sessions_left_running(&host_id, &project_ids, &options);
            Ok(ending.await?)
        })
    }

    fn remove_shell_folder(
        &self,
        folder: &str,
    ) -> Option<LocalBoxFuture<'static, Result<Option<ProjectFolderLeft>, Failure>>> {
        let (admin, folder) = (self.admin.clone()?, folder.to_owned());
        Some(Box::pin(async move {
            Ok(admin.remove_shell_folder(&folder).await)
        }))
    }
}

impl fmt::Debug for AppOpenedParts {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AppOpenedParts")
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for AppHosts {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("AppHosts").finish_non_exhaustive()
    }
}
