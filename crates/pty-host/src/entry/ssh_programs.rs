//! Ends an `ssh` and what it started by the rules for every program of the app (`child-tree-stop.ts`).

use std::sync::Arc;

use kangentic_agent_common::Platform;
use kangentic_agent_common::process::{ChildHandle, ExitStatus, Processes, Signal, SignalTarget};
use kangentic_agent_common::shared::child_tree_stop::{ChildTreeStopOptions, ChildTrees};
use kangentic_remote_link::process::StopMode;
use kangentic_remote_link::system_programs::{ProgramTree, StopTree};
use tokio::runtime::Handle;

/// A program of `remote-link`, as `ChildTrees` takes one.
struct SshProgram {
    tree: ProgramTree,
    processes: Arc<dyn Processes>,
}

impl ChildHandle for SshProgram {
    fn pid(&self) -> Option<u32> {
        Some(self.tree.pid)
    }

    /// `ChildTrees` only asks whether it ended, so any code will do.
    fn exit_status(&self) -> ExitStatus {
        ExitStatus {
            code: self.tree.has_ended().then_some(0),
            signal: None,
        }
    }

    fn write_stdin(&self, _: &[u8]) {}

    fn end_stdin(&self) {}

    fn kill(&self, signal: Signal) -> bool {
        // Its pid may name another process once it has ended.
        !self.tree.has_ended()
            && self
                .processes
                .signal(SignalTarget::Process(self.tree.pid), Some(signal))
                .is_ok()
    }
}

/// `runtime` waits between asking a program to end and ending it.
pub(super) fn stop_tree(processes: Arc<dyn Processes>, platform: Platform, runtime: Handle) -> StopTree {
    let trees = ChildTrees::new(Arc::clone(&processes), platform);
    Arc::new(move |tree, mode| {
        let _inside = runtime.enter();
        let options = ChildTreeStopOptions::leading_group(tree.leads_group);
        let child: Arc<dyn ChildHandle> = Arc::new(SshProgram {
            tree,
            processes: Arc::clone(&processes),
        });
        match mode {
            StopMode::Tree => trees.stop_child_tree(&child, options),
            StopMode::TreeNow => trees.kill_child_tree_now(&*child, options),
        }
    })
}
