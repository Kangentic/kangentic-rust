//! What a paired phone asks of the app, through the parts that the core makes for the link. Only a core with agents has them,
//! and here none starts: each task is one that no agent works on.

use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_git_worktrees::git::local_only_commits::LocalBranch;
use kangentic_ipc_handlers::app::Background as _;
use kangentic_mobile_bridge::app::ChecksFailure;
use kangentic_mobile_bridge::phone_tasks::{PauseOutcome, PhoneMove, ToolCall, UnsavedWorkProbe};
use kangentic_protocol::wire::payloads::StartSessionOutcome;
use kangentic_shared_types::TaskMoveInput;
use tokio::sync::oneshot;

use super::board_messages::cell;
use super::git_messages::fill_repository;
use super::*;
use crate::remote::phones::for_tests::{AsAPhone, as_a_phone};
use crate::shared::OnTheDesk;

/// Does `work` on the desk's thread, as the link does what a phone asks.
async fn asked<T: Send + 'static>(
    desktop: &Desktop,
    work: impl FnOnce(AsAPhone) -> LocalBoxFuture<'static, T> + Send + 'static,
) -> T {
    let (tell, told) = oneshot::channel();
    let begin = move |_: &Desk| {
        let work = work(as_a_phone().expect("this core has a link to the phones"));
        OnTheDesk.spawn(Box::pin(async move {
            // Without an answer the test fails by itself.
            let _ = tell.send(work.await);
        }));
        Ok(())
    };
    desktop.desk.ask(begin).await.unwrap();
    let told = tokio::time::timeout(Duration::from_secs(60), told).await;
    told.expect("a phone gets an answer").unwrap()
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn a_phone_moves_a_task_and_hears_why_no_agent_starts_or_ends() {
    let desktop = start_with_agents();
    let project = desktop.project_id().await;
    let task = desktop.create("From a phone", "To Do").await;
    let done = desktop.column("Done").await;
    let input = TaskMoveInput {
        task_id: task.id.clone(),
        target_swimlane_id: done,
        target_position: None,
    };
    let project_path = desktop.project_path().await;

    let (waiting, of_project) = (task.id.clone(), project.clone());
    let (start, open, pause) = asked(&desktop, move |phone| {
        Box::pin(async move {
            let start = phone.tasks.start(&of_project, &waiting).await;
            let start = start.err().map(|error| error.to_string());
            let open = phone.tasks.open(&of_project, &waiting).await.unwrap();
            let nobody = Box::new(|| panic!("nothing runs that could be paused"));
            let pause = phone.tasks.pause(&of_project, &waiting, nobody).await;
            (start, open.outcome, pause.unwrap())
        })
    })
    .await;
    let start = start.expect("no agent works in this column");
    assert!(start.contains("To Do"), "{start}");
    assert!(open == StartSessionOutcome::NotEligible);
    assert_eq!(pause, PauseOutcome::NotLive);

    let told = asked(&desktop, move |phone| {
        Box::pin(async move {
            let told = Rc::<std::cell::Cell<u32>>::default();
            let counted = Rc::clone(&told);
            let asked = PhoneMove {
                input,
                project_id: project,
                project_path,
            };
            let on_committed = Box::new(move || counted.set(counted.get() + 1));
            let moving = phone.tasks.move_task(asked, on_committed);
            moving.await.unwrap();
            told.get()
        })
    })
    .await;
    assert_eq!(told, 1);
    let finished = desktop.finished().await;
    assert_eq!(finished.len(), 1);
    assert_eq!(finished[0].id, task.id);
    let origin = "SELECT origin FROM task_moves ORDER BY rowid DESC LIMIT 1";
    assert_eq!(cell(&desktop, origin).await.as_deref(), Some("mobile"));
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn a_phone_sees_what_a_task_would_lose_and_what_its_pull_request_needs() {
    let desktop = start_with_agents();
    let project = desktop.project_id().await;
    let project_path = desktop.project_path().await;
    let folder = Path::new(&project_path).to_owned();
    fill_repository(&folder);
    let task = desktop.create("work", "To Do").await;
    let checkout = desktop.give_worktree(&task, &folder).await;
    std::fs::write(checkout.join("changed.txt"), "kept\n").unwrap();
    git_messages::git(&checkout, &["commit", "-q", "-a", "-m", "kept"]);
    std::fs::write(checkout.join("changed.txt"), "three\n").unwrap();
    std::fs::write(checkout.join("new.txt"), "new\n").unwrap();

    let checkout = checkout.display().to_string();
    let branch = LocalBranch {
        name: "work".to_owned(),
        base_branch: "main".to_owned(),
    };
    let (in_worktree, on_branch) = asked(&desktop, move |phone| {
        Box::pin(async move {
            let probe = UnsavedWorkProbe::default();
            let in_worktree = phone.tasks.unsaved_in_worktree(&checkout, probe.clone());
            let on_branch = phone.tasks.unsaved_on_branch(&project_path, branch, probe);
            (in_worktree.await.unwrap(), on_branch.await.unwrap())
        })
    })
    .await;
    assert!(in_worktree.has_pending_changes);
    assert_eq!(in_worktree.uncommitted_file_count, Number::from(2_u32));
    assert_eq!(in_worktree.current_branch.as_deref(), Some("work"));
    assert!(on_branch.has_pending_changes);
    assert_eq!(on_branch.uncommitted_file_count, Number::from(0_u32));
    assert_eq!(on_branch.unpushed_commit_count, Number::from(1_u32));

    let (listed, sent) = asked(&desktop, move |phone| {
        Box::pin(async move {
            let checks = phone.pull_requests;
            let listed = checks.list_checks(&task.id, &project).await;
            let sent = checks.send_failed_checks(&task.id, &project).await;
            let refused = match sent {
                Err(ChecksFailure::Other(caught)) => caught.to_string(),
                _ => "it was sent".to_owned(),
            };
            (matches!(listed, Ok(None)), refused)
        })
    })
    .await;
    assert!(listed, "the task has no pull request");
    assert!(sent.contains("This task has no pull request"), "{sent}");
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn a_phone_runs_a_tool_on_the_project_it_names_and_only_on_one_that_is_there() {
    let desktop = start_with_agents();
    let project = desktop.project_id().await;
    let (columns, is_known, start) = asked(&desktop, move |phone| {
        Box::pin(async move {
            let run = phone.tools.of_project(&project).unwrap().unwrap();
            let columns = run(ToolCall {
                tool: "list_columns".to_owned(),
                params: serde_json::Map::new(),
                attachments: Vec::new(),
            });
            let columns = json!(columns.await.unwrap()).to_string();
            let is_known = phone.tools.of_project("nobody").unwrap().is_some();
            let start = phone.terminals.start("nobody", None).await;
            (
                columns,
                is_known,
                start.err().map(|error| error.to_string()),
            )
        })
    })
    .await;
    assert!(columns.contains("Planning"), "{columns}");
    assert!(!is_known);
    assert!(
        start.is_some(),
        "no terminal starts in a project that is not there"
    );
}
