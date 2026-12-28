//! The watcher's list of processes, asked of the host (`host-process-tree-probe.ts`).

use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::background_shell::ProcessProbe;
use kangentic_activity_tracking::background_shell::process_tree::ProcessInfo;
use kangentic_agent_common::process::Processes;
use kangentic_agent_common::shared::process_liveness::is_process_alive;

/// Asks the host. `list` answers `None` when the host did not, and the watcher then takes this cycle for one
/// with no list.
pub struct HostProcessProbe<List> {
    processes: Arc<dyn Processes>,
    list: List,
}

impl<List> HostProcessProbe<List>
where
    List: Fn() -> LocalBoxFuture<'static, Option<Vec<ProcessInfo>>>,
{
    pub const fn new(processes: Arc<dyn Processes>, list: List) -> Self {
        Self { processes, list }
    }
}

impl<List> ProcessProbe for HostProcessProbe<List>
where
    List: Fn() -> LocalBoxFuture<'static, Option<Vec<ProcessInfo>>>,
{
    fn is_alive(&self, pid: u32) -> bool {
        is_process_alive(&*self.processes, pid)
    }

    /// Runs on the `LocalSet` of the caller.
    fn list_all(&self, done: Box<dyn FnOnce(Vec<ProcessInfo>)>) {
        let answer = (self.list)();
        tokio::task::spawn_local(async move { done(answer.await.unwrap_or_default()) });
    }

    /// The host owns what it lists with.
    fn dispose(&self) {}
}
