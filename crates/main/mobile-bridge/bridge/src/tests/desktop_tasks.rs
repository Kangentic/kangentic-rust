//! What the desktop is asked when a phone starts or opens a task, looks for unsaved work or moves a card.

use std::cell::RefCell;
use std::error::Error;
use std::rc::Rc;

use futures_util::FutureExt as _;
use futures_util::future::{LocalBoxFuture, ready};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_automations::app::ErrorFacts;
use kangentic_error_reporting::refusal::RefusalError;
use kangentic_git_worktrees::git::local_only_commits::LocalBranch;
use kangentic_ipc_task_handlers::app::Failure;
use kangentic_ipc_task_handlers::git::git_diff::ProbeOptions;
use kangentic_ipc_task_handlers::sessions::session_start::{TaskOpen, TaskStart};
use kangentic_pr::git_actions::action_target::GitActionError;
use kangentic_protocol::wire::payloads::StartSessionOutcome;
use kangentic_shared_domain::workflows::WorkflowMoveOrigin;
use kangentic_shared_types::{GitPendingChangesResult, Number, PRChecks, PrChecksSendResult};

use super::desktop_boards::desk;
use crate::app::{ChecksFailure, PhoneBoards as _};
use crate::desktop::{TaskChecks, list_checks_for_phone, phone_move_check, send_checks_for_phone};
use crate::desktop_actions::{
    TaskStarts, UnsavedLooks, open_for_phone, start_for_phone, unsaved_in_worktree_for_phone,
    unsaved_on_branch_for_phone,
};
use crate::phone_tasks::UnsavedWorkProbe;

type Heard = Rc<RefCell<Vec<String>>>;

/// Writes down what it is asked. A start answers as `start` says.
struct Starts {
    heard: Heard,
    start: fn() -> Result<TaskStart, Failure>,
}

impl TaskStarts for Starts {
    fn start_task<'call>(
        &'call self,
        project_id: &'call str,
        task_id: &'call str,
    ) -> LocalBoxFuture<'call, Result<TaskStart, Failure>> {
        let asked = format!("start {project_id} {task_id}");
        self.heard.borrow_mut().push(asked);
        ready((self.start)()).boxed_local()
    }

    fn open_task<'call>(
        &'call self,
        project_id: &'call str,
        task_id: &'call str,
    ) -> LocalBoxFuture<'call, TaskOpen> {
        let asked = format!("open {project_id} {task_id}");
        self.heard.borrow_mut().push(asked);
        ready(TaskOpen::NotEligible).boxed_local()
    }
}

#[test]
fn a_phones_start_and_open_name_its_project_and_task_and_pass_on_a_refusal() {
    let heard = Heard::default();
    let starts = |start: fn() -> Result<TaskStart, Failure>| Starts {
        heard: Rc::clone(&heard),
        start,
    };

    let live = start_for_phone(starts(|| Ok(TaskStart::Live)), "project-9", "task-1");
    let live = live.now_or_never().unwrap().unwrap();
    assert!(live.outcome == StartSessionOutcome::Live);

    let refused = starts(|| Err(Caught::named("Error", "the task is done").into()));
    let refused = start_for_phone(refused, "project-9", "task-2");
    let Err(error) = refused.now_or_never().unwrap() else {
        panic!("a refusal is told as a start");
    };
    assert_eq!(error.to_string(), "the task is done");

    let opened = open_for_phone(starts(|| Ok(TaskStart::Live)), "project-9", "task-3");
    let opened = opened.now_or_never().unwrap().unwrap();
    assert!(opened.outcome == StartSessionOutcome::NotEligible);

    assert_eq!(
        *heard.borrow(),
        [
            "start project-9 task-1",
            "start project-9 task-2",
            "open project-9 task-3"
        ]
    );
}

/// Writes down what it is asked, and whether git may ask for a password there.
struct Looks(Heard);

impl Looks {
    fn said(&self, place: String, options: &ProbeOptions) -> GitPendingChangesResult {
        let quiet = options.non_interactive;
        self.0.borrow_mut().push(format!("{place} {quiet}"));
        GitPendingChangesResult {
            has_pending_changes: true,
            uncommitted_file_count: Number::new(2.0),
            unpushed_commit_count: Number::ZERO,
            current_branch: None,
        }
    }
}

impl UnsavedLooks for Looks {
    fn in_worktree<'call>(
        &'call self,
        worktree: &'call str,
        options: &'call ProbeOptions,
    ) -> LocalBoxFuture<'call, GitPendingChangesResult> {
        ready(self.said(format!("worktree {worktree}"), options)).boxed_local()
    }

    fn on_branch<'call>(
        &'call self,
        project_path: &'call str,
        branch: &'call LocalBranch,
        options: &'call ProbeOptions,
    ) -> LocalBoxFuture<'call, GitPendingChangesResult> {
        let place = format!(
            "branch {project_path} {} from {}",
            branch.name, branch.base_branch
        );
        ready(self.said(place, options)).boxed_local()
    }
}

/// A phone warns of what it is told here before it moves a task to where its worktree is removed.
#[test]
fn a_phones_look_for_unsaved_work_goes_to_the_checkout_it_names() {
    let heard = Heard::default();
    let looks = Rc::new(Looks(Rc::clone(&heard)));
    let probe = || UnsavedWorkProbe {
        owner: None,
        auto_cleanup: None,
        pull_request: None,
    };

    let found = unsaved_in_worktree_for_phone(Rc::clone(&looks), "/work/one", probe());
    let found = found.now_or_never().unwrap().unwrap();
    assert!(found.has_pending_changes);
    assert_eq!(found.uncommitted_file_count, Number::new(2.0));

    let branch = LocalBranch {
        name: "task/one".to_owned(),
        base_branch: "main".to_owned(),
    };
    let found = unsaved_on_branch_for_phone(looks, "/work/nine", branch, probe());
    assert!(found.now_or_never().unwrap().unwrap().has_pending_changes);

    assert_eq!(
        *heard.borrow(),
        [
            "worktree /work/one true",
            "branch /work/nine task/one from main true"
        ]
    );
}

/// Writes down what it is asked. Nothing is failing, and a send is refused.
struct Checks(Heard);

impl TaskChecks for Checks {
    fn listed<'call>(
        &'call self,
        task_id: &'call str,
        project_id: Option<&'call str>,
    ) -> LocalBoxFuture<'call, Result<Option<PRChecks>, GitActionError>> {
        let asked = format!("list {task_id} {project_id:?}");
        self.0.borrow_mut().push(asked);
        ready(Ok(None)).boxed_local()
    }

    fn sent<'call>(
        &'call self,
        task_id: &'call str,
        project_id: Option<&'call str>,
        longest_message: usize,
    ) -> LocalBoxFuture<'call, Result<PrChecksSendResult, GitActionError>> {
        let asked = format!("send {task_id} {project_id:?} {longest_message}");
        self.0.borrow_mut().push(asked);
        ready(Err(RefusalError::new("No check failed.").into())).boxed_local()
    }
}

struct Unnamed;

impl ErrorFacts for Unnamed {
    fn caught(&self, error: &(dyn Error + 'static)) -> Caught {
        Caught::named("Error", &error.to_string())
    }
}

/// What a phone sends here is typed into the task's agent.
#[test]
fn a_phones_checks_are_those_of_the_project_it_names_and_a_refusal_reaches_it() {
    let heard = Heard::default();
    let facts: Rc<dyn ErrorFacts> = Rc::new(Unnamed);

    let checks = Checks(Rc::clone(&heard));
    let listed = list_checks_for_phone(checks, Rc::clone(&facts), "task-1", "project-9");
    assert!(matches!(listed.now_or_never(), Some(Ok(None))));

    let checks = Checks(Rc::clone(&heard));
    let sent = send_checks_for_phone(checks, facts, "task-2", "project-9");
    let Some(Err(ChecksFailure::Other(error))) = sent.now_or_never() else {
        panic!("a refused send is not told as one");
    };
    assert_eq!(error.error().message, "No check failed.");

    assert_eq!(
        *heard.borrow(),
        [
            r#"list task-1 Some("project-9")"#,
            r#"send task-2 Some("project-9") 20000"#
        ]
    );
}

/// A running workflow lets its task's own agent move it, so a phone must not be taken for one.
#[tokio::test]
async fn a_move_from_a_phone_is_checked_as_the_phones_own() {
    let desk = desk();
    let column = desk.boards.columns("one").unwrap()[0].id.clone();
    let id = desk.task("one", &column, "Held");
    let repos = desk.boards.repos.of(Some("one")).unwrap();
    let task = repos.tasks().get_by_id(&id).unwrap().unwrap();

    let asked = phone_move_check("one", &task, "column-2");

    assert_eq!(asked.project_id, "one");
    assert_eq!(asked.task.id, id);
    assert_eq!(asked.to_swimlane_id, "column-2");
    assert!(asked.origin == WorkflowMoveOrigin::Mobile);
    assert!(!asked.mover_is_task_agent);
}
