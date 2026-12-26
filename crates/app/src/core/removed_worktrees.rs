//! Who is told that a worktree goes away: what watches its folder, and the CLIs that remember it.

use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::wsl_distro::{WslDistroFacts, WslDistros};
use kangentic_app_config::config::app_config;
use kangentic_app_messages::main_thread::MainThread;
use kangentic_app_services::app::Failure;
use kangentic_app_services::task_cleanup::outside::Distros;
use kangentic_app_services::task_cleanup::removed_worktrees::RemovedWorktrees;
use tokio::sync::oneshot;

use super::agents::AgentSide;
use super::desk::Desk;
use super::git::GitSide;
use super::shared::{OnTheDesk, Shared};

struct AppDistros(Arc<WslDistros>);

impl Distros for AppDistros {
    fn is_running<'a>(&'a self, distro: &'a str) -> LocalBoxFuture<'a, bool> {
        Box::pin(self.0.is_running(distro))
    }

    fn facts<'a>(&'a self, distro: &'a str) -> LocalBoxFuture<'a, Result<WslDistroFacts, Failure>> {
        Box::pin(async move { Ok(self.0.resolve_facts(distro).await?) })
    }
}

/// `setWorktreeRemovingListener`: Windows tells a watcher of a folder that is gone about it without an end.
pub fn let_go_of_removed(git: &GitSide) {
    let watcher = git.watcher.clone();
    let removing = move |path: String| {
        watcher.release_under(&path);
        Box::pin(async { Ok(()) }) as _
    };
    git.worktrees
        .set_worktree_removing_listener(Some(Arc::new(removing)));
}

/// `setWorktreeRemovedListener`. The agents write into the settings of their CLIs, so this belongs to a core that has
/// agents, which is one in the test container.
pub fn tell_the_agents(
    desk: &Desk,
    shared: &Shared,
    git: &GitSide,
    known: &AgentSide,
) -> Rc<RemovedWorktrees> {
    let settings = desk.configs.clone();
    let removed = Rc::new(RemovedWorktrees {
        agents: Rc::clone(&shared.agents.agents),
        distros: Rc::new(AppDistros(Arc::clone(&known.distros))),
        platform: Platform::current(),
        cli_paths_of: Some(Rc::new(move |project_path| {
            let settings = settings.effective_config(Some(project_path.as_ref()));
            Some(app_config(&settings).agent.cli_paths)
        })),
    });
    let agents = MainThread::of(&removed, &OnTheDesk);
    let gone = move |path: String| {
        let (done, told) = oneshot::channel::<()>();
        agents.tell(move |agents| {
            let agents = Rc::clone(agents);
            tokio::task::spawn_local(async move {
                agents.notify_removed(&path).await;
                drop(done);
            });
        });
        Box::pin(async move {
            // It ends without a word, and so does a core that is gone.
            let _ = told.await;
            Ok(())
        }) as _
    };
    git.worktrees.set_worktree_removed_listener(Some(Arc::new(gone)));
    removed
}
