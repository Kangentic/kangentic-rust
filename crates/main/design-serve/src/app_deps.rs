//! `designServeDepsFrom` and `registerDesignServe` of `design-serve.ts`: the servers in the app itself. What
//! other parts of the app do for them is behind [`DesignServeApp`], because those parts are not ported yet.

use std::collections::HashSet;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    AppConfigDevServer, BoardServeConfig, SpawnRemote, SpawnSessionInput, SwimlaneRole,
};
use tokio::net::TcpStream;

use super::{
    Answer, DesignServeDeps, DesignServes, ReleaseOutput, ServeShell, ServeTarget, WorktreeBuild,
    diff_hash_of, serve_ledger_key,
};
use kangentic_git_core::error::Cause;
use kangentic_git_core::git::{Git, blocking};

const CONNECT_TIMEOUT: Duration = Duration::from_millis(1000);

/// What a target is worked out from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServedTask {
    pub swimlane_id: String,
    pub worktree_path: Option<String>,
    /// The role of the column it is in.
    pub lane_role: Option<SwimlaneRole>,
}

/// `reserveDevPorts(projectId, ledgerKey, count, options)`
#[derive(Debug, Clone, PartialEq)]
pub struct DevPortRequest {
    pub project_id: String,
    pub ledger_key: String,
    /// How many the key is to have, with the ones it has.
    pub count: usize,
    /// The range to take them from.
    pub range: AppConfigDevServer,
    /// The ports in use on the project's other computer, when it is on one.
    pub taken_on_host: Option<HashSet<u16>>,
}

/// `hostAccessFor(hostId)`, as far as it is used here.
pub trait HostPorts: Send + Sync {
    /// `access.listeningPorts()`
    fn listening_ports(&self) -> Answer<'_, Vec<u16>>;
}

/// Told of a session that exits, and its exit code.
pub type ExitListener = Box<dyn Fn(&str, Option<i64>) + Send + Sync>;
/// Told of what a session that is subscribed to prints.
pub type DataTapListener = Box<dyn Fn(&str, &str) + Send + Sync>;

/// Whether something listens on an address of this computer.
pub trait Connector: Send + Sync {
    /// Connects and lets go again. `false` when nothing answered in time.
    fn connects(&self, address: SocketAddr, timeout: Duration) -> BoxFuture<'_, bool>;
}

/// The network of this computer.
pub struct SystemConnector;

impl Connector for SystemConnector {
    fn connects(&self, address: SocketAddr, timeout: Duration) -> BoxFuture<'_, bool> {
        Box::pin(async move {
            let connection = tokio::time::timeout(timeout, TcpStream::connect(address)).await;
            matches!(connection, Ok(Ok(_)))
        })
    }
}

/// The parts of the app's `IpcContext`, and of modules another task ports, that a server needs.
///
/// A function that gives a `Result`, and the port ledger and the host of a project, may read a database or a
/// file. They are called where blocking is fine. The other ones that are not async must not block.
pub trait DesignServeApp: Send + Sync {
    /// `boardConfigManager.getServeForPath(projectPath)`
    fn serve_for_path(&self, project_path: &str) -> Result<Option<BoardServeConfig>, Cause>;
    /// `resolveProjectContext(context, projectId).projectPath`
    fn project_path_of(&self, project_id: &str) -> Result<Option<String>, Cause>;
    /// `getProjectRepos(context, projectId)`: the task, and its column.
    fn task_of(&self, project_id: &str, task_id: &str) -> Result<Option<ServedTask>, Cause>;
    /// `projectRepo.getById(projectId)?.remote != null`
    fn is_remote_project(&self, project_id: &str) -> Result<bool, Cause>;
    /// `configManager.getEffectiveConfig(projectPath).devServer`
    fn dev_server_config(&self, project_path: Option<&str>) -> Result<AppConfigDevServer, Cause>;
    /// `getDevPortsForTask(ledgerKey)`
    fn dev_ports_for_task(&self, ledger_key: &str) -> Vec<u16>;
    /// `reserveDevPorts`
    fn reserve_dev_ports(&self, request: DevPortRequest) -> Answer<'_, Vec<u16>>;
    /// `releaseDevPortForTask(ledgerKey)`
    fn release_dev_port_for_task(&self, ledger_key: &str);
    /// `getPortForwardPlan()?.hostOfProject(projectId)`
    fn host_of_project(&self, project_id: &str) -> Result<Option<String>, Cause>;
    /// `getPortForwardPlan()?.syncNow()`
    fn sync_port_forwards(&self) -> Answer<'_, ()>;
    /// `hostAccessFor(hostId)`
    fn host_access_for(&self, host_id: &str) -> Option<Arc<dyn HostPorts>>;
    /// `resolveShellRemote({ projectPath, cwd })`
    fn resolve_shell_remote<'a>(
        &'a self,
        project_path: &'a str,
        cwd: &'a str,
    ) -> Answer<'a, Option<SpawnRemote>>;
    /// `sessionManager.getShell()`
    fn shell(&self) -> Answer<'_, String>;
    /// `sessionManager.spawn(input)`
    fn spawn_session(&self, input: SpawnSessionInput) -> Answer<'_, ()>;
    /// `sessionManager.subscribeDataTap(sessionId)`
    fn subscribe_data_tap(&self, session_id: &str) -> ReleaseOutput;
    /// `sessionManager.endShellPane(sessionId)`
    fn end_shell_pane<'a>(&'a self, session_id: &'a str) -> Answer<'a, ()>;
    /// `closeDesignBrowserOnServer(taskId, servedUrl)`
    fn close_design_browser_on_server(&self, task_id: &str, served_url: &str);
    /// `sessionManager.on('exit', listener)`
    fn on_exit(&self, listener: ExitListener);
    /// `sessionManager.on('data-tap', listener)`
    fn on_data_tap(&self, listener: DataTapListener);
}

/// `registerDesignServe(context)`
pub fn register_design_serve(serves: &DesignServes, git: &Git, app: &Arc<dyn DesignServeApp>) {
    let deps = AppDeps::new(git.clone(), Arc::clone(app), Arc::new(SystemConnector));
    serves.set_deps(Some(Arc::new(deps)));
    let told = serves.clone();
    app.on_exit(Box::new(move |session_id, exit_code| {
        told.note_serve_exit(session_id, exit_code);
    }));
    let told = serves.clone();
    app.on_data_tap(Box::new(move |session_id, data| {
        told.note_serve_output(session_id, data);
    }));
}

/// `designServeDepsFrom(context)`
pub struct AppDeps {
    git: Git,
    app: Arc<dyn DesignServeApp>,
    connector: Arc<dyn Connector>,
}

impl AppDeps {
    /// The ones of this app.
    #[must_use]
    pub fn new(git: Git, app: Arc<dyn DesignServeApp>, connector: Arc<dyn Connector>) -> Self {
        Self {
            git,
            app,
            connector,
        }
    }

    /// `acceptsConnection(port)`: some servers listen on one kind of address only.
    async fn accepts_connection(&self, port: u16) -> bool {
        let accepts = |address: SocketAddr| self.connector.connects(address, CONNECT_TIMEOUT);
        accepts((Ipv4Addr::LOCALHOST, port).into()).await
            || accepts((Ipv6Addr::LOCALHOST, port).into()).await
    }
}

impl DesignServeDeps for AppDeps {
    fn serve_for(&self, project_path: &str) -> Result<Option<BoardServeConfig>, Cause> {
        self.app.serve_for_path(project_path)
    }

    fn target(&self, project_id: &str, task_id: &str) -> Result<Option<ServeTarget>, Cause> {
        let project_path = self.app.project_path_of(project_id)?;
        let Some(project_path) = project_path.filter(|path| !path.is_empty()) else {
            return Ok(None);
        };
        let Some(serve) = self.app.serve_for_path(&project_path)? else {
            return Ok(None);
        };
        let Some(task) = self.app.task_of(project_id, task_id)? else {
            return Ok(None);
        };
        if matches!(
            task.lane_role,
            Some(SwimlaneRole::Todo | SwimlaneRole::Done)
        ) {
            return Ok(None);
        }
        let is_remote = self.app.is_remote_project(project_id)?;
        let is_there = |path: &String| {
            !path.is_empty() && (is_remote || self.git.parts().files.stat(path).is_ok())
        };
        let cwd = task.worktree_path.filter(is_there);
        Ok(Some(ServeTarget {
            project_id: project_id.to_owned(),
            cwd: cwd.unwrap_or_else(|| project_path.clone()),
            project_path,
            task_id: task_id.to_owned(),
            swimlane_id: task.swimlane_id,
            serve,
        }))
    }

    fn reserve_port<'a>(
        &'a self,
        project_id: &'a str,
        task_id: &'a str,
    ) -> Answer<'a, Option<u16>> {
        Box::pin(async move {
            let ledger_key = serve_ledger_key(task_id);
            let (app, key, project) = (
                Arc::clone(&self.app),
                ledger_key.clone(),
                project_id.to_owned(),
            );
            let (held, host_id, range) = blocking(move || {
                let held = app.dev_ports_for_task(&key);
                let host_id = app.host_of_project(&project)?;
                let project_path = app.project_path_of(&project)?;
                let range = app.dev_server_config(project_path.as_deref())?;
                Ok::<_, Cause>((held, host_id, range))
            })
            .await?;
            let taken_on_host = match &host_id {
                Some(host_id) => {
                    let Some(access) = self.app.host_access_for(host_id) else {
                        return Ok(None);
                    };
                    Some(access.listening_ports().await?.into_iter().collect())
                }
                None => None,
            };
            let request = DevPortRequest {
                project_id: project_id.to_owned(),
                ledger_key,
                count: held.len() + 1,
                range,
                taken_on_host,
            };
            let ports = self.app.reserve_dev_ports(request).await?;
            let fresh = ports.into_iter().find(|port| !held.contains(port));
            if fresh.is_some() && host_id.is_some() {
                self.app.sync_port_forwards().await?;
            }
            Ok(fresh)
        })
    }

    fn release_port<'a>(&'a self, task_id: &'a str) -> BoxFuture<'a, ()> {
        let (app, ledger_key) = (Arc::clone(&self.app), serve_ledger_key(task_id));
        Box::pin(blocking(move || app.release_dev_port_for_task(&ledger_key)))
    }

    fn read_build<'a>(&'a self, cwd: &'a str) -> Answer<'a, WorktreeBuild> {
        Box::pin(async move {
            let run = async |args: &[&str]| -> Result<String, Cause> {
                let output = self.git.run_git_command(cwd, args).await;
                output.map_err(|error| Arc::new(error) as Cause)
            };
            let commit = js::trim(&run(&["rev-parse", "HEAD"]).await?).to_owned();
            let diff = run(&["diff", "HEAD", "--no-ext-diff", "--no-color"]).await?;
            let untracked = run(&["ls-files", "--others", "--exclude-standard"]).await?;
            let untracked: Vec<&str> = untracked
                .split('\n')
                .map(js::trim)
                .filter(|line| !line.is_empty())
                .collect();
            let dirty = !js::trim(&diff).is_empty() || !untracked.is_empty();
            Ok(WorktreeBuild {
                commit,
                dirty,
                diff_hash: dirty.then(|| diff_hash_of(&diff, &untracked)),
            })
        })
    }

    fn shell_for<'a>(&'a self, project_path: &'a str, cwd: &'a str) -> Answer<'a, ServeShell> {
        Box::pin(async move {
            let remote = self.app.resolve_shell_remote(project_path, cwd).await?;
            let shell_name = match &remote {
                Some(remote) => remote.shell_name.clone(),
                None => self.app.shell().await?,
            };
            Ok(ServeShell { shell_name, remote })
        })
    }

    fn spawn(&self, input: SpawnSessionInput) -> Answer<'_, ()> {
        self.app.spawn_session(input)
    }

    fn subscribe_output(&self, session_id: &str) -> ReleaseOutput {
        self.app.subscribe_data_tap(session_id)
    }

    fn end_session<'a>(&'a self, session_id: &'a str) -> Answer<'a, ()> {
        self.app.end_shell_pane(session_id)
    }

    fn is_listening<'a>(&'a self, project_id: &'a str, port: u16) -> Answer<'a, bool> {
        Box::pin(async move {
            let (app, project) = (Arc::clone(&self.app), project_id.to_owned());
            if let Some(host_id) = blocking(move || app.host_of_project(&project)).await? {
                let Some(access) = self.app.host_access_for(&host_id) else {
                    return Ok(false);
                };
                let listening = access.listening_ports().await;
                if !listening.is_ok_and(|ports| ports.contains(&port)) {
                    return Ok(false);
                }
            }
            Ok(self.accepts_connection(port).await)
        })
    }

    fn close_browser(&self, task_id: &str, served_url: &str) {
        self.app.close_design_browser_on_server(task_id, served_url);
    }

    fn now_ms(&self) -> i64 {
        self.git.parts().clock.now_ms()
    }

    fn sleep(&self, duration: Duration) -> BoxFuture<'_, ()> {
        Box::pin(tokio::time::sleep(duration))
    }
}

#[cfg(test)]
#[path = "app_deps_tests.rs"]
mod tests;
