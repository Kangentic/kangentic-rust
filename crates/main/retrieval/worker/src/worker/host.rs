//! What the worker's process has for the methods: the real databases, the thread that copies their logs, and the app at
//! the other end (`context` of `retrieval-worker.ts`).

use std::collections::HashSet;
use std::io;
use std::ops::ControlFlow;
use std::path::Path;
use std::sync::{Arc, Mutex};

use kangentic_activity_tracking::EventLogs;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_launch::conversation::stream_jsonl_records;
use kangentic_config::databases::{DatabaseHandle, Databases};
use kangentic_config::platform::AppNapCheckResult;
use kangentic_retrieval_index::branch_git::BranchGit;
use kangentic_retrieval_index::store::connection::{IndexDatabase, ProjectDatabases};
use kangentic_retrieval_index::worker::worker_messages::{EventMessage, FromWorkerMessage};
use serde_json::{Map, Value};

use super::app_nap::{Post, WorkerAppNap};
use super::checkpoints::{CheckpointRow, CheckpointRunner, passive_checkpoint};
use super::methods::WorkerHost;
use crate::error::{WorkerDatabases, WorkerError};
use crate::lock;

pub(super) struct ProcessHost {
    pub databases: Databases,
    /// The projects the app closed. They are never opened again.
    pub closed: Mutex<HashSet<String>>,
    pub checkpoints: Arc<CheckpointRunner>,
    pub branch: BranchGit,
    /// Why the last database opened without its extension for vectors.
    pub vec_load_error: Arc<Mutex<Option<String>>>,
    pub app_nap: Arc<WorkerAppNap>,
    pub post: Post,
}

impl ProcessHost {
    /// Whether a project's database is there, when it failed with a code that says it would not open. It only looks:
    /// to open the file and close it again would drop this process's locks on it, on macOS and Linux.
    pub(super) fn is_unopened_file_there(&self, code: &str, project_id: &str) -> Option<bool> {
        let path = || self.databases.paths().project_database(project_id);
        code.starts_with("SQLITE_CANTOPEN").then(|| path().exists())
    }
}

impl ProjectDatabases for ProcessHost {
    type Database = DatabaseHandle;

    fn open(&self, project_id: &str) -> Option<DatabaseHandle> {
        self.open_or_fail(project_id).ok()
    }
}

impl WorkerDatabases for ProcessHost {
    fn open_or_fail(&self, project_id: &str) -> Result<DatabaseHandle, WorkerError> {
        if self.is_closed(project_id) {
            return Err(WorkerError::ProjectClosed(project_id.to_owned()));
        }
        Ok(self.databases.project(project_id)?.handle())
    }
}

impl WorkerHost for ProcessHost {
    type Branch = BranchGit;

    fn branch(&self) -> &BranchGit {
        &self.branch
    }

    fn is_closed(&self, project_id: &str) -> bool {
        lock(&self.closed).contains(project_id)
    }

    async fn close(&self, project_id: &str) {
        // First, so that a request under way does not open it again.
        lock(&self.closed).insert(project_id.to_owned());
        self.databases.close_project(project_id);
        let path = self.databases.paths().project_database(project_id);
        self.checkpoints.close(&path).await;
    }

    async fn checkpoint(&self, project_id: &str) -> Result<Option<CheckpointRow>, WorkerError> {
        if self.is_closed(project_id) {
            return Err(WorkerError::ProjectClosed(project_id.to_owned()));
        }
        let path = self.databases.paths().project_database(project_id);
        if let Some(copied) = self.checkpoints.copy(&path)
            && let Ok(copied) = copied.await
        {
            let row = copied.map_err(|error| WorkerError::Read(error.to_string()))?;
            return Ok(Some(row));
        }
        // There is no thread, or it ended before it answered.
        let database = self.open_or_fail(project_id)?;
        let row = database.with(|connection| {
            tracing::trace_span!("db:checkpoint-tick")
                .in_scope(|| Ok(passive_checkpoint(connection)?))
        })?;
        Ok(Some(row))
    }

    fn vec_load_error(&self) -> Option<String> {
        lock(&self.vec_load_error).clone()
    }

    fn tell(&self, event: EventMessage) {
        (self.post)(FromWorkerMessage::Event(event));
    }

    fn app_nap_self_check(&self) -> AppNapCheckResult {
        self.app_nap.self_check()
    }
}

/// The event logs of the sessions, on this computer's disk.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemEventLogs;

impl EventLogs for SystemEventLogs {
    fn check(&self, file: &Path) -> io::Result<()> {
        std::fs::metadata(file).map(drop)
    }

    fn read_records(&self, file: &Path, on_record: &mut dyn FnMut(&Map<String, Value>)) -> bool {
        stream_jsonl_records(&SystemFiles, &file.to_string_lossy(), |record, _| {
            on_record(&record);
            ControlFlow::Continue(())
        })
    }
}

#[cfg(test)]
mod tests {
    use kangentic_agent_common::Platform;
    use kangentic_agent_common::process::{
        Child, Processes, Signal, SignalError, SignalTarget, SpawnOptions,
    };
    use kangentic_agent_common::utility_process::off_main_cli::OffMain;
    use kangentic_config::config::{AppPaths, LaunchEnvironment};
    use kangentic_config::databases::ProjectAccess;
    use kangentic_config::disk::LocalDisk;
    use kangentic_config::platform::{
        AppNapActivity, AppNapCalls, AppNapCheckOutcome, AppNapToken, NativeCallError,
    };
    use kangentic_database::SystemStamps;

    use super::*;

    struct NoProcesses;

    impl Processes for NoProcesses {
        fn spawn(&self, command: &str, _args: &[String], _options: &SpawnOptions) -> Child {
            unreachable!("a test started {command}")
        }

        fn signal(&self, _: SignalTarget, _: Option<Signal>) -> Result<(), SignalError> {
            unreachable!("a test signalled a process")
        }
    }

    struct Token;

    impl AppNapToken for Token {
        fn end(self: Box<Self>) -> Result<(), NativeCallError> {
            Ok(())
        }
    }

    struct Calls;

    impl AppNapCalls for Calls {
        fn begin(&self) -> Result<Box<dyn AppNapToken>, NativeCallError> {
            Ok(Box::new(Token))
        }
    }

    fn databases(folder: &Path, access: ProjectAccess) -> Databases {
        let text = |path: &Path| path.to_string_lossy().into_owned();
        let paths = AppPaths::new(&LaunchEnvironment {
            arguments: Vec::new(),
            data_dir: Some(text(&folder.join("data"))),
            app_data: Some(text(&folder.join("settings"))),
            home: text(folder),
        })
        .unwrap();
        Databases::new(paths, Arc::new(LocalDisk), Arc::new(SystemStamps), access)
    }

    fn host_over(folder: &Path, checkpoints: CheckpointRunner) -> ProcessHost {
        let post: Post = Arc::new(drop);
        let app_nap = WorkerAppNap::new(
            |reporter, on_state| {
                AppNapActivity::new(Some(Box::new(Calls)), reporter, Some(on_state))
            },
            &post,
        );
        let off_main = OffMain::new(Arc::new(NoProcesses), Platform::Windows, None);
        ProcessHost {
            databases: databases(folder, ProjectAccess::Guest),
            closed: Mutex::default(),
            checkpoints: Arc::new(checkpoints),
            branch: BranchGit::new(Arc::new(off_main)),
            vec_load_error: Arc::default(),
            app_nap: Arc::new(app_nap),
            post,
        }
    }

    #[tokio::test]
    async fn it_copies_by_itself_without_a_thread_and_never_opens_a_closed_project() {
        let folder = tempfile::tempdir().unwrap();
        let app = databases(folder.path(), ProjectAccess::Owner);
        app.project("p").unwrap();

        let host = host_over(folder.path(), CheckpointRunner::without_a_thread());
        let copied = host.checkpoint("p").await.unwrap().unwrap();
        assert_eq!((copied.busy, copied.log), (0, copied.checkpointed));
        assert!(host.checkpoint("gone").await.is_err());
        assert_eq!(
            host.app_nap_self_check().outcome,
            AppNapCheckOutcome::Passed
        );
        host.close("p").await;
        let refused = host.checkpoint("p").await;
        assert!(
            matches!(&refused, Err(WorkerError::ProjectClosed(id)) if id == "p"),
            "{refused:?}"
        );

        // A thread that is there says why it could not copy.
        let host = host_over(folder.path(), CheckpointRunner::start());
        let failed = host.checkpoint("gone").await;
        assert!(matches!(failed, Err(WorkerError::Read(_))), "{failed:?}");
    }
}
