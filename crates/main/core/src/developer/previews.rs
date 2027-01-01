//! The previews of the app that agents start from a worktree: how one is found, stopped and given projects of its own, and
//! the tools that inspect it.

use std::rc::Rc;
use std::sync::{Arc, OnceLock};

use async_trait::async_trait;
use futures_util::future::{BoxFuture, FutureExt as _, LocalBoxFuture};
use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::SystemClock;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::process::SystemProcesses;
use kangentic_agent_common::shared::child_env::process_environment;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_core::registry::AgentRegistry;
use kangentic_agent_core::server::DevtoolsRegister;
use kangentic_agent_mcp_http::ToolError;
use kangentic_agent_mcp_http::tools::diagnostics_tools::RunningApp as _;
use kangentic_browser_cdp::DiskShotFiles;
use kangentic_devtools::app_data::AppData;
use kangentic_devtools::preview::clones::{
    PreviewAgents, PreviewCloneParts, PreviewClones, PreviewGit,
};
use kangentic_devtools::preview::instances::{LocalPreviewServers, Previews, ProjectWorktrees};
use kangentic_devtools::preview::lockfile::Lockfiles;
use kangentic_devtools::preview::stop::{PreviewStopBounds, PreviewStops, ProcessListing};
use kangentic_devtools_screens::mcp::bridge::LocalBridgeServers;
use kangentic_devtools_screens::mcp::{
    FindWorktrees, PreviewToolParts, register_devtools_mcp_tools,
};
use kangentic_diagnostics::memory::process_list::parent_of_the_core;
use kangentic_ipc_task_lifecycle::cleanup::task_cleanup::outside::WorktreePreviews;
use kangentic_run_guard::RunGuard;
use kangentic_workflows::app::Projects as _;

use super::sessions::SessionsForTools;
use crate::agent::tools_here::CoreItself;

pub fn lockfiles() -> Lockfiles {
    Lockfiles {
        files: Arc::new(SystemFiles),
        shots: Arc::new(DiskShotFiles),
        processes: Arc::new(SystemProcesses),
        clock: Arc::new(SystemClock),
        platform: Platform::current(),
    }
}

/// What is made after the server for agents, whose tools ask for it.
pub struct ToolsLater {
    pub itself: Arc<CoreItself>,
    pub guard: RunGuard,
}

/// Registers the tools that inspect a preview, once for each caller.
pub fn tools_of_agents(later: Arc<OnceLock<ToolsLater>>) -> Option<DevtoolsRegister> {
    let servers =
        LocalPreviewServers::new().and_then(|servers| Ok((servers, LocalBridgeServers::new()?)));
    let (servers, bridges) = match servers {
        Ok(servers) => servers,
        Err(error) => {
            tracing::error!("[devtools] the tools for previews are not there: {error}");
            return None;
        }
    };
    let previews = Previews {
        lockfiles: lockfiles(),
        servers: Arc::new(servers),
    };
    let bridges = Arc::new(bridges);
    Some(Arc::new(move |tools, resolver, captures| {
        let Some(made) = later.get() else {
            return;
        };
        let itself = Arc::clone(&made.itself);
        let worktrees: FindWorktrees = Arc::new(move || worktrees_of(Arc::clone(&itself)));
        let project = resolver.default_project();
        // A project that is gone has no captures to copy either.
        let folder = made.itself.projects.context_path(&project.project_id);
        let project_path = folder.ok().flatten().unwrap_or_default();
        register_devtools_mcp_tools(
            tools,
            PreviewToolParts {
                previews: previews.clone(),
                servers: bridges.clone(),
                worktrees,
                guard: made.guard.clone(),
                project_path,
                captures: captures.clone(),
            },
        );
    }))
}

fn worktrees_of(
    itself: Arc<CoreItself>,
) -> BoxFuture<'static, Result<Vec<ProjectWorktrees>, ToolError>> {
    async move {
        let listed = itself.worktrees(None, Arc::new(|_| None)).await?;
        let of_project = listed.into_iter().map(|project| ProjectWorktrees {
            project_id: project.project_id,
            project_name: project.project_name,
            worktrees: project.worktrees,
        });
        Ok(of_project.collect())
    }
    .boxed()
}

/// Asks the previews of a task's worktree to stop, before the worktree goes. It ends no process itself.
pub struct StopsOfPreviews(pub Rc<OnceLock<SessionsForTools>>);

impl WorktreePreviews for StopsOfPreviews {
    fn stop<'a>(&'a self, worktree_paths: &'a [String]) -> LocalBoxFuture<'a, ()> {
        let listing = self.0.get().cloned();
        let stops = PreviewStops {
            files: Arc::new(SystemFiles),
            processes: Arc::new(SystemProcesses),
            clock: Arc::new(SystemClock),
            platform: Platform::current(),
            own_pid: std::process::id(),
            parent_pid: parent_of_the_core(),
            listing: listing.map(|sessions| Arc::new(sessions) as Arc<dyn ProcessListing>),
            bounds: PreviewStopBounds::default(),
        };
        async move {
            // It writes to the log what it did.
            stops.stop(worktree_paths).await;
        }
        .boxed_local()
    }
}

/// Writes to the agent's settings in the home folder that the agents have. That is the user's own only in a preview with real
/// agents, and there nothing changes but what is said of this preview's folders (`Starting::agents`).
pub struct TrustOfAgents(pub Arc<AgentRegistry>);

#[async_trait]
impl PreviewAgents for TrustOfAgents {
    async fn ensure_trust(&self, agent: &str, folder: &str) -> Result<(), String> {
        let Some(adapter) = self.0.get(agent) else {
            return Ok(());
        };
        let trusted = adapter.ensure_trust(folder, None);
        trusted.await.map_err(|error| error.to_string())
    }

    async fn decline_external_instruction_imports(
        &self,
        agent: &str,
        folder: &str,
    ) -> Result<(), String> {
        let adapter = self.0.get(agent);
        let Some(declined) =
            adapter.and_then(|adapter| adapter.decline_external_instruction_imports(folder))
        else {
            return Ok(());
        };
        declined.await.map_err(|error| error.to_string())
    }
}

/// The projects of a preview. Each is a clone below the test projects.
pub fn clones(
    app: AppData,
    off_main: Arc<OffMain>,
    agents: Arc<dyn PreviewAgents>,
) -> PreviewClones {
    PreviewClones::new(PreviewCloneParts {
        app,
        git: PreviewGit {
            off_main,
            environment: process_environment(),
            platform: Platform::current(),
        },
        agents,
        files: Arc::new(SystemFiles),
        clock: Arc::new(SystemClock),
    })
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use kangentic_agent_common::elsewhere::Elsewhere;
    use kangentic_config::databases::{Databases, ProjectAccess};
    use kangentic_config::disk::LocalDisk;
    use kangentic_database::SystemStamps;

    use super::*;
    use crate::desk::app_paths;
    use crate::outside::{FoldersOfReports, Log};
    use crate::tests::git_messages::{fill_repository, git};
    use kangentic_git_worktrees::git::only_git::OnlyGit;

    struct TrustsNothing;

    #[async_trait]
    impl PreviewAgents for TrustsNothing {
        async fn ensure_trust(&self, _: &str, _: &str) -> Result<(), String> {
            Ok(())
        }

        async fn decline_external_instruction_imports(
            &self,
            _: &str,
            _: &str,
        ) -> Result<(), String> {
            Ok(())
        }
    }

    /// The guard lets through one command that reads the worktree. This is that command as the clones ask it.
    // runs-here: the only process is git, in a temp folder
    #[tokio::test]
    async fn the_guard_lets_a_preview_copy_its_worktree() {
        let folder = tempfile::tempdir().unwrap();
        let worktree = folder.path().join("worktree");
        std::fs::create_dir(&worktree).unwrap();
        fill_repository(&worktree);
        let from = worktree.display().to_string();

        let guard = RunGuard::new(&folder.path().join("data")).unwrap();
        let stamps = Arc::new(SystemStamps);
        let data = AppData {
            databases: Arc::new(Databases::new(
                app_paths(&guard).unwrap(),
                Arc::new(LocalDisk),
                stamps.clone(),
                ProjectAccess::Owner,
            )),
            stamps,
            dev_ports: Arc::default(),
            roots: Arc::new(FoldersOfReports),
            log: Arc::new(Log),
        };
        let only_git = OnlyGit::new(
            guard,
            folder.path().join("texts"),
            Arc::new(SystemProcesses),
        );
        let programs = Elsewhere(Arc::new(only_git.previews(Some(from.clone()))));
        let off_main = OffMain::new(Arc::new(programs), Platform::current(), None);

        let copies = clones(data, Arc::new(off_main), Arc::new(TrustsNothing));
        for name in ["Project 1", "Project 2"] {
            let project = copies.create(&from).await.unwrap();
            assert_eq!(project.name, name);
            let commit = |folder: &Path| git(folder, &["rev-parse", "HEAD"]);
            assert_eq!(commit(Path::new(&project.path)), commit(&worktree));
        }
    }
}
