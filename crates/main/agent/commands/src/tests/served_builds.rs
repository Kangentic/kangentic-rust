//! The builds that drawings are compared with, as the commands ask for them. Nothing is run or listened to.

use std::sync::Arc;
use std::time::Duration;

use futures_util::future::{BoxFuture, ready};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_design_serve::{
    Answer, DesignServeDeps, DesignServes, ReleaseOutput, ServeShell, ServeTarget, WorktreeBuild,
};
use kangentic_git_core::error::Cause;
use kangentic_shared_types::{BoardServeConfig, SpawnSessionInput};

use crate::app::ServedBuilds;

struct NoReports;

impl ErrorReports for NoReports {
    fn report_handled_error(&self, _: &Caught, _: ReportDetails) -> bool {
        true
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

fn config() -> BoardServeConfig {
    BoardServeConfig {
        command: "npm run serve -- --port {{port}}".to_owned(),
        url: "http://127.0.0.1:{{port}}/demo/".to_owned(),
    }
}

/// A project whose command is up at once.
struct UpAtOnce;

impl DesignServeDeps for UpAtOnce {
    fn serve_for(&self, project_path: &str) -> Result<Option<BoardServeConfig>, Cause> {
        Ok((project_path == "/a").then(config))
    }

    fn target(&self, project_id: &str, task_id: &str) -> Result<Option<ServeTarget>, Cause> {
        Ok(Some(ServeTarget {
            project_id: project_id.to_owned(),
            project_path: "/a".to_owned(),
            task_id: task_id.to_owned(),
            swimlane_id: "lane".to_owned(),
            cwd: "/a/worktree".to_owned(),
            serve: config(),
        }))
    }

    fn reserve_port<'a>(&'a self, _: &'a str, _: &'a str) -> Answer<'a, Option<u16>> {
        Box::pin(ready(Ok(Some(7123))))
    }

    fn release_port<'a>(&'a self, _: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(ready(()))
    }

    fn read_build<'a>(&'a self, _: &'a str) -> Answer<'a, WorktreeBuild> {
        Box::pin(ready(Ok(WorktreeBuild {
            commit: "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678".to_owned(),
            dirty: false,
            diff_hash: None,
        })))
    }

    fn shell_for<'a>(&'a self, _: &'a str, _: &'a str) -> Answer<'a, ServeShell> {
        Box::pin(ready(Ok(ServeShell {
            shell_name: "bash".to_owned(),
            remote: None,
        })))
    }

    fn spawn(&self, _: SpawnSessionInput) -> Answer<'_, ()> {
        Box::pin(ready(Ok(())))
    }

    fn subscribe_output(&self, _: &str) -> ReleaseOutput {
        Box::new(|| {})
    }

    fn end_session<'a>(&'a self, _: &'a str) -> Answer<'a, ()> {
        Box::pin(ready(Ok(())))
    }

    fn is_listening<'a>(&'a self, _: &'a str, _: u16) -> Answer<'a, bool> {
        Box::pin(ready(Ok(true)))
    }

    fn close_browser(&self, _: &str, _: &str) {}

    fn now_ms(&self) -> i64 {
        1_797_588_000_000
    }

    fn sleep(&self, _: Duration) -> BoxFuture<'_, ()> {
        Box::pin(ready(()))
    }
}

#[tokio::test]
async fn a_server_that_is_up_is_told_for_its_task_and_among_all() {
    let serves = DesignServes::new(Arc::new(NoReports));
    serves.set_deps(Some(Arc::new(UpAtOnce)));
    let told: &dyn ServedBuilds = &serves;
    assert!(told.has_serve_command("/a"));
    assert!(!told.has_serve_command("/b"));
    assert_eq!(told.of_task("task-1"), None);
    assert!(told.all().is_empty());

    serves.ensure_design_serve("a", "task-1").wait().await;
    let build = told.of_task("task-1").unwrap();
    assert_eq!(build.url, "http://127.0.0.1:7123/demo/");
    assert_eq!(told.all(), [build]);
}
