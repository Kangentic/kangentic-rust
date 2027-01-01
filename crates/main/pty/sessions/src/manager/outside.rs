//! What the session manager asks of the app and of crates that have not landed.

use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::files::EntryKind;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_pty_lifecycle::Platform;
use kangentic_pty_lifecycle::lifecycle::deferred_kill::DeferredKillRegistry;
use kangentic_pty_lifecycle::lifecycle::first_output_tracker::FirstOutputWaits;
use kangentic_pty_lifecycle::lifecycle::session_file_manager::SessionFileManager;
use kangentic_pty_lifecycle::main_thread::{MainThread, SessionFiles};
use kangentic_pty_lifecycle::pty_handle::PtyHandle;
use kangentic_pty_lifecycle::remote_sessions::{
    LiveRefusalInput, LiveRefusals, RemoteSessions, SiblingHostRemoval,
};
use kangentic_pty_lifecycle::spawn::start_error::LiveRefusal;
use kangentic_pty_output::process_tag;
use kangentic_pty_output::process_tag::directories::resolve_task_directories;
use kangentic_pty_output::process_tag::paths::Files;
use kangentic_pty_output::process_tag::tag::WslShellSpec;
use kangentic_pty_output::process_tag::wsl::{
    Wsl, WslReap, WslReapTask, reap_tagged_processes_in_wsl,
};
use kangentic_remote_hosts::sessions::live_spawn_refusal::{
    sibling_host_removal, unsettled_refusal,
};
use kangentic_shared_types::{ExitSequenceStep, Session};
use kangentic_usage_stats::ToolCallTotals;
use tokio::sync::{mpsc as main_mpsc, oneshot};

use crate::events::{RemoteFileChunk, RemoteHookFile};
use crate::queue::SessionQueue;
use crate::registry::SessionRegistry;
use crate::turns::Answer;

/// A terminal that is to end without its session, in the arguments of `gracefulPtyShutdown`.
pub struct GracefulEnd {
    pub pty: Rc<dyn PtyHandle>,
    pub exit_sequence: Vec<ExitSequenceStep>,
    pub console_close_is_graceful: bool,
    /// Takes the terminal off its row.
    pub clear_pty: Box<dyn FnOnce()>,
    /// `awaitSessionExit(emitter, sessionId, timeoutMs)`: whether the session told of its exit in that time.
    pub await_exit: Box<dyn Fn(Duration) -> Answer<bool>>,
}

/// What `killAllSessions` works on.
pub struct AllSessions<'a> {
    pub rows: &'a SessionRegistry,
    pub queue: &'a SessionQueue,
    pub files: &'a SessionFileManager,
    pub first_output: &'a FirstOutputWaits,
    pub deferred_kills: &'a DeferredKillRegistry,
    /// A young agent gets its time to exit by itself.
    pub allow_grace: bool,
}

/// `PtyKillReport`
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PtyKillReport {
    pub pids: Vec<u32>,
    pub killed_count: usize,
    pub deferred_count: usize,
}

/// `src/main/pty/shutdown/` and `shutdown-state.ts`.
pub trait Shutdown {
    /// `isShuttingDown()`
    fn is_shutting_down(&self) -> bool;

    /// `PTY_EXIT_DRAIN_DEADLINE_MS`
    fn exit_drain_deadline(&self) -> Duration;

    /// `writeExitSequence(pty, steps)`
    fn write_exit_sequence(&self, pty: &Rc<dyn PtyHandle>, steps: &[ExitSequenceStep]);

    /// `gracefulPtyShutdown(options)`. It begins within the call.
    fn end_gracefully(&self, end: GracefulEnd) -> LocalBoxFuture<'static, ()>;

    /// `killAllSessions(context, options)`
    fn end_all(&self, sessions: AllSessions<'_>) -> PtyKillReport;
}

/// Hears the session, and the conversation it runs.
pub type HearSessionId = Box<dyn Fn(&str, &str)>;

/// `RemoteSessionRelay`, which carries the files of sessions on SSH hosts.
pub trait RemoteRelay: RemoteSessions {
    fn on_session_id_found(&self, listener: HearSessionId);
    fn set_agent_session_id(&self, session_id: &str, agent_session_id: &str);
    /// `None` when the relay knows no such session.
    fn transcript_settled(&self, session_id: &str) -> Option<LocalBoxFuture<'static, ()>>;
    fn deliver(&self, file: &RemoteHookFile);
    fn deliver_chunk(&self, chunk: &RemoteFileChunk);
}

/// An app that settles no refusal: `unsettledRefusal()`.
pub(super) struct NoSettler;

impl LiveRefusals for NoSettler {
    fn settle(&self, _input: LiveRefusalInput) -> LocalBoxFuture<'static, LiveRefusal> {
        Box::pin(std::future::ready(unsettled_refusal()))
    }

    fn sibling_host_removal(
        &self,
        sibling_id: &str,
        held_here: &[String],
        live_session_ids: Option<&[String]>,
    ) -> SiblingHostRemoval {
        sibling_host_removal(sibling_id, held_here, live_session_ids)
    }
}

/// What a paired phone does with terminals.
pub trait MobileTerminals {
    /// The phone chose the size of this terminal.
    fn is_size_held(&self, session_id: &str) -> bool;
    /// The phone shows this terminal.
    fn has_stream_subscriber(&self, session_id: &str) -> bool;
}

/// The totals of a task's runs before this one.
pub trait EarlierRuns {
    /// # Errors
    /// When the records cannot be read.
    fn read_tool_totals(&self, session: &Session) -> Result<ToolCallTotals, Caught>;

    /// Starts to look up token counts that the records lack, and does not wait for it.
    fn fill_missing_result_tokens(&self, session: &Session);
}

/// Finds the folders whose leftover programs belong to a task.
pub trait TaskFolders: Send + Sync {
    fn directories_of(
        &self,
        project_path: Option<&str>,
        worktree_path: Option<&str>,
        home: &str,
        platform: Platform,
    ) -> Vec<String>;
}

/// [`TaskFolders`] of the app, over its disk.
pub struct TaskFoldersOnDisk(pub Arc<dyn SessionFiles>);

impl Files for TaskFoldersOnDisk {
    fn real_path(&self, path: &str) -> Option<String> {
        self.0.real_path(path).ok()
    }

    fn is_file(&self, path: &str) -> bool {
        self.0
            .stat(path)
            .is_ok_and(|stat| stat.kind == EntryKind::File)
    }
}

impl TaskFolders for TaskFoldersOnDisk {
    fn directories_of(
        &self,
        project_path: Option<&str>,
        worktree_path: Option<&str>,
        home: &str,
        platform: Platform,
    ) -> Vec<String> {
        let platform = match platform {
            Platform::Windows => process_tag::paths::Platform::Windows,
            Platform::MacOs => process_tag::paths::Platform::MacOs,
            Platform::Linux => process_tag::paths::Platform::Linux,
        };
        resolve_task_directories(project_path, worktree_path, home, platform, self)
    }
}

/// Ends leftover programs inside a WSL distro.
pub trait DistroReaper {
    /// `keep_task` is asked again just before anything is ended, because a task can have started by then.
    fn reap(
        &self,
        spec: WslShellSpec,
        tasks: Vec<WslReapTask>,
        keep_task: Rc<dyn Fn(&str) -> bool>,
    ) -> LocalBoxFuture<'static, WslReap>;
}

/// [`DistroReaper`] of the app. The programs run on another thread, which asks this one about each task.
pub struct OffMainDistroReaper<Run> {
    pub main: MainThread,
    pub wsl: Arc<Run>,
}

impl<Run: Wsl + Send + Sync + 'static> DistroReaper for OffMainDistroReaper<Run> {
    fn reap(
        &self,
        spec: WslShellSpec,
        tasks: Vec<WslReapTask>,
        keep_task: Rc<dyn Fn(&str) -> bool>,
    ) -> LocalBoxFuture<'static, WslReap> {
        let (ask, mut asked) = main_mpsc::unbounded_channel::<(String, mpsc::Sender<bool>)>();
        let (finish, finished) = oneshot::channel();
        let wsl = self.wsl.clone();
        self.main.tasks.off_main(Box::new(move || {
            let is_kept = |task_id: &str| {
                let (answer, answered) = mpsc::channel();
                // With nobody left to ask, the app ends, and nothing more is stopped.
                ask.send((task_id.to_owned(), answer)).is_ok() && answered.recv().unwrap_or(false)
            };
            let reap = reap_tagged_processes_in_wsl(&spec, &tasks, &*wsl, is_kept);
            // Nobody waits any more when this fails.
            let _ = finish.send(reap);
        }));
        Box::pin(async move {
            while let Some((task_id, answer)) = asked.recv().await {
                let _ = answer.send(keep_task(&task_id));
            }
            match finished.await {
                Ok(reap) => reap,
                // The work never ran, which only happens while the app ends.
                Err(_) => std::future::pending().await,
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::testing::disk::MemoryDisk;

    #[test]
    fn a_terminal_of_a_host_that_nobody_holds_any_more_is_ended_only_when_that_is_known() {
        let held = ["session-1".to_owned()];
        let live = ["session-2".to_owned()];
        let removal = |held: &[String], live: Option<&[String]>| {
            NoSettler.sibling_host_removal("session-1", held, live)
        };

        assert!(matches!(removal(&held, None), SiblingHostRemoval::AtExit));
        assert!(matches!(removal(&[], Some(&live)), SiblingHostRemoval::Now));
        assert!(matches!(removal(&[], None), SiblingHostRemoval::Keep));
    }

    #[test]
    fn a_tasks_folder_that_is_a_file_is_told_from_a_folder() {
        let files = BTreeMap::from([("/project/.git".to_owned(), "gitdir: x".to_owned())]);
        let folders = TaskFoldersOnDisk(Arc::new(MemoryDisk::new(files)));

        assert!(folders.is_file("/project/.git"));
        assert!(!folders.is_file("/project"));
        assert!(!folders.is_file("/project/none"));
    }
}
