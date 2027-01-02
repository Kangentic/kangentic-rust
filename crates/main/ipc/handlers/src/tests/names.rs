//! `fixtures/record/names.ts`

use std::cell::Cell;
use std::error::Error;
use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use jiff::Timestamp;
use kangentic_agent_common::agent::cli::agent_cli_not_found::AgentCliNotFoundError;
use kangentic_agent_mcp_http::error::ToolError;
use kangentic_analytics::analytics::umami::UmamiProps;
use kangentic_analytics::analytics::usage::AnalyticsFeature;
use kangentic_app_traits::PartError;
use kangentic_boards_shared::error::BoardError;
use kangentic_config::config::BoardFileError;
use kangentic_core_link::Request;
use kangentic_db_repositories::RepositoryError;
use kangentic_error_reporting::refusal::{RefusalError, SignInRefusedError};
use kangentic_error_reporting::user_configuration_error::UserConfigurationError;
use kangentic_ipc_task_handlers::projects::directory_move::MoveError;
use kangentic_ipc_task_lifecycle::tasks::task_write_announce::SenderPage;
use kangentic_ipc_task_lifecycle::worktrees::worktree_setup_error::WorktreeSetupError;
use kangentic_pr::git_actions::action_target::GitActionError;
use kangentic_project_boards::ProjectBoardError;
use kangentic_pty_host::request_errors::HostRequestError;
use kangentic_pty_lifecycle::lifecycle::session_spawn_flow::SpawnError;
use kangentic_pty_lifecycle::spawn::agent_start_refused::{AgentStartRefusedError, StartRefusal};
use kangentic_pty_sessions::manager::StartError as TerminalStartError;
use kangentic_remote_hosts::error::HostError;
use kangentic_shared_types::ipc::{self, GIT_READY_BASE_BRANCH, SESSION_READY_TRANSIENT};
use kangentic_transition_engine::transition_engine::{GroupError, StartError};
use kangentic_window_api::messages::analytics;
use kangentic_workflows::WorkflowError;
use serde_json::{Value, json};

use super::cases;
use crate::command_terminals::CommandTerminalStartError;
use crate::register_all::messages::{self, Answering, Answers, Has, caught, link_failure};
use crate::register_all::renderer_reports::UsageCounts;

/// A part that no message is meant to reach.
#[derive(Clone, Copy)]
struct NoPart;

impl<Part: ?Sized> Has<Part> for NoPart {
    fn part(&self) -> Rc<Part> {
        unreachable!()
    }
}

#[derive(Default)]
struct Names(Vec<&'static str>);

impl Answers for Names {
    fn answer<R: Request>(&mut self, _: impl Fn(SenderPage, R) -> Answering<R::Answer> + 'static) {
        self.0.push(R::NAME);
    }
}

fn registered(file: &str) -> Vec<&'static str> {
    let mut names = Names::default();
    let to = &mut names;
    match file {
        "accounts" => messages::accounts(to, &NoPart),
        "projects" => messages::projects(to, &NoPart),
        "task-move" => messages::task_moves(to, &NoPart),
        "task-settings" => messages::task_settings(to, &NoPart),
        "leftover-processes" => messages::leftover_processes(to, &NoPart),
        "local-artifacts" => {
            messages::artifacts(to, &NoPart);
            messages::design_guide(to, &NoPart, Timestamp::now);
        }
        "command-terminals" => messages::command_terminals(to, &NoPart),
        "board" => messages::board(to, &NoPart),
        "backlog" => {
            messages::backlog(to, &NoPart);
            messages::board_connections(to, &NoPart);
        }
        "git-diff" => messages::git_diff(to, &NoPart),
        "git-actions" => messages::git_actions(to, &NoPart),
        "browser" => messages::browser(to, &NoPart),
        "search" => messages::search(to, &NoPart),
        "phone-settings" => messages::phone_settings(to, &NoPart),
        "monitor" => messages::monitor(to, &NoPart),
        "paused-tasks" => messages::paused_tasks(to, &NoPart),
        "mcp-server" => messages::mcp_server(to, &NoPart),
        "task-details" => messages::task_details(to, &NoPart),
        "pop-outs" => messages::pop_outs(to, &NoPart),
        "task-crud" => messages::task_crud(to, &NoPart),
        "task-archive" => messages::task_archive(to, &NoPart),
        "task-branch" => messages::task_branch(to, &NoPart),
        "workflows" => {
            messages::workflows(to, &NoPart);
            messages::workflow_starts(to, &NoPart);
        }
        "transcripts" => messages::transcripts(to, &NoPart),
        "usage-stats" => messages::usage_stats(to, &NoPart),
        "system" => {
            messages::settings(to, &NoPart);
            messages::agents(to, &NoPart);
            messages::agent_commands(to, &NoPart);
            messages::shell(to, &NoPart);
            messages::project_git(to, &NoPart);
            messages::handoffs(to, &NoPart);
            messages::dialogs(to, &NoPart);
            messages::windows(to, &NoPart);
            messages::notifications(to, &NoPart);
            messages::clipboard(to, &NoPart);
        }
        other => panic!("no handlers {other}"),
    }
    names.0.sort_unstable();
    names.0
}

#[test]
fn every_message_of_the_original_has_its_handler() {
    for case in cases("registered-messages") {
        let mut names = registered(&case.argument::<String>(0));
        // Better than the original: a shell is made ready before its terminal is asked for, and a task's base is
        // fetched before the task starts.
        names.retain(|name| ![SESSION_READY_TRANSIENT, GIT_READY_BASE_BRANCH].contains(name));
        case.assert_returns(&names);
    }
}

/// 0.74.0 has none of them, so they are in no recording of it.
#[test]
fn each_message_of_a_projects_boards_has_its_handler() {
    let mut names = Names::default();
    messages::project_boards(&mut names, &NoPart);
    let all = [
        ipc::PROJECT_BOARDS_LIST,
        ipc::PROJECT_BOARDS_CREATE,
        ipc::PROJECT_BOARDS_RENAME,
        ipc::PROJECT_BOARDS_REORDER,
        ipc::PROJECT_BOARDS_DELETE,
    ];
    assert_eq!(names.0, all);
}

#[test]
fn a_failure_keeps_its_class_and_who_can_put_it_right() {
    for case in cases("failure-classes") {
        let kind: String = case.argument(0);
        let text = "Why".to_owned();
        let no = || RefusalError::new(&text);
        // The same error, as each crate hands it on.
        let errors: Vec<Box<dyn Error>> = match &*kind {
            "refusal" => vec![
                no().into(),
                GitActionError::from(no()).into(),
                RepositoryError::Refused(text.clone()).into(),
                WorkflowError::Refused(text.clone()).into(),
                WorkflowError::App(Box::new(no())).into(),
                WorkflowError::Shared(Rc::new(WorkflowError::Refused(text.clone()))).into(),
                BoardError::Refusal(text.clone()).into(),
                HostError::refusal(&text).into(),
                GroupError::Rows(RepositoryError::Refused(text.clone())).into(),
                StartError::Rows(RepositoryError::Refused(text.clone())).into(),
                ProjectBoardError::NameTaken(text.clone()).into(),
                ProjectBoardError::ProjectGone(text.clone()).into(),
                ProjectBoardError::Database(RepositoryError::Refused(text.clone())).into(),
            ],
            "sign-in" => vec![SignInRefusedError::new(&text).into()],
            "artifact" => vec![
                PartError::Refused(text.clone()).into(),
                GitActionError::from(PartError::Refused(text.clone())).into(),
                ProjectBoardError::Project(PartError::Refused(text.clone())).into(),
            ],
            "user-configuration" => vec![
                UserConfigurationError::new(&text).into(),
                HostError::user_configuration(&text).into(),
                StartError::Configuration(UserConfigurationError::new(&text)).into(),
            ],
            "board-file" => vec![
                BoardFileError::Unreadable(no()).into(),
                ProjectBoardError::File(BoardFileError::Unreadable(no())).into(),
            ],
            "no-program" => vec![
                AgentCliNotFoundError::new("claude", "Why").into(),
                StartError::CliNotFound(AgentCliNotFoundError::new("claude", "Why")).into(),
            ],
            "removed-host" => {
                vec![HostError::user_configuration_named("RemoteHostRemovedError", &text).into()]
            }
            "workflow" => vec![WorkflowError::Request(text.clone()).into()],
            "terminal-start" => vec![CommandTerminalStartError::SpawnFailed(text.clone()).into()],
            "plain" => vec![text.clone().into()],
            other => panic!("no error {other}"),
        };
        for error in errors {
            // One that a report has read already is still the same.
            for error in [&*error, &caught(&*error), &ToolError(caught(&*error))] {
                let error: &dyn Error = error;
                let failure = link_failure(error);
                let is_the_users = caught(error).facts().is_user_configuration;
                case.assert_returns(&(failure.name, is_the_users, failure.code));
                assert!(failure.message.contains(&text), "{}", failure.message);
            }
        }
    }
}

#[test]
fn a_failure_of_a_start_keeps_the_name_the_original_gives_it() {
    let ended = TerminalStartError::from(SpawnError::Ended);
    let refused = TerminalStartError::from(SpawnError::from(AgentStartRefusedError::from(
        StartRefusal::CommandTooLong,
    )));
    let timeout = HostRequestError::timeout("spawn");
    let setup = WorktreeSetupError::new(RefusalError::new("Why").into());
    // The classes of `agent-start-refused.ts`, `abort-utils.ts`, `pty-host-request-errors.ts` and
    // `worktree-setup-error.ts`.
    assert_eq!(link_failure(&ended).name, "AbortError");
    assert_eq!(link_failure(&refused).name, "AgentCommandTooLongError");
    assert_eq!(link_failure(&timeout).name, "PtyHostTimeoutError");
    let setup = link_failure(&setup);
    assert_eq!(
        (&*setup.name, &*setup.message),
        ("Error", "Worktree setup failed: Why")
    );
}

/// The user did nothing wrong, so it is reported.
#[test]
fn a_board_that_was_not_made_because_of_a_defect_is_no_refusal() {
    let read = caught(&ProjectBoardError::NotDone);
    assert_eq!(read.error().name.as_deref(), Some("Error"));
    assert!(!read.facts().is_user_configuration);
}

/// The page shows the name and the text of an error, so both have to come through whatever it is wrapped in.
#[test]
fn a_workflow_that_failed_halfway_keeps_what_stopped_it() {
    let stopped = WorkflowError::PartlyReset {
        cause: Box::new(WorkflowError::Refused("Why".to_owned())),
        done: "#1, #2".to_owned(),
    };
    let read = caught(&stopped);
    let shown = "Why Already reset to To Do: #1, #2.";
    assert_eq!(read.error().name.as_deref(), Some("Error"));
    assert_eq!(read.error().message, shown);
    // The report reads the cause, and says nothing of a refusal.
    let cause = read.cause().unwrap();
    assert_eq!(cause.error().name.as_deref(), Some("RefusalError"));
    assert!(cause.facts().is_user_configuration && !read.facts().is_user_configuration);

    let closed = link_failure(&WorkflowError::DatabaseClosed);
    assert_eq!(
        (&*closed.name, &*closed.message),
        ("TypeError", "The database connection is not open")
    );
    // The code that Node has for a folder copied into itself.
    let into_itself = MoveError::Refused {
        code: "ERR_FS_CP_EINVAL",
        message: "Invalid src or dest".to_owned(),
    };
    let code = link_failure(&into_itself).code;
    assert_eq!(code.as_deref(), Some("ERR_FS_CP_EINVAL"));
}

#[derive(Default)]
struct OneClient {
    asked: Cell<u32>,
}

impl UsageCounts for OneClient {
    fn track_event(&self, _: &str, _: UmamiProps) {
        unreachable!()
    }

    fn track_feature_used(&self, _: AnalyticsFeature) {
        unreachable!()
    }

    fn client_id(&self) -> Option<String> {
        self.asked.set(self.asked.get() + 1);
        Some("client".to_owned())
    }
}

/// Asks every handler that takes no parameter, and waits for none.
#[derive(Default)]
struct AskAll(Vec<(&'static str, LocalBoxFuture<'static, Value>)>);

impl Answers for AskAll {
    fn answer<R: Request>(
        &mut self,
        handler: impl Fn(SenderPage, R) -> Answering<R::Answer> + 'static,
    ) {
        let Ok(asked) = serde_json::from_value(json!({})) else {
            return;
        };
        let page = SenderPage {
            id: 1,
            is_destroyed: false,
        };
        let answer = handler(page, asked);
        self.0
            .push((R::NAME, Box::pin(async { json!(answer.await.unwrap()) })));
    }
}

#[test]
fn a_handler_without_a_wait_has_done_its_work_before_anybody_waits() {
    let client = Rc::new(OneClient::default());
    let counts: Rc<dyn UsageCounts> = client.clone();
    let mut asked = AskAll::default();
    messages::analytics(&mut asked, &counts);
    let [(name, answer)] = &mut *asked.0 else {
        panic!("one message has no parameter");
    };
    assert_eq!(
        (*name, client.asked.get()),
        (analytics::GetClientId::NAME, 1)
    );
    assert_eq!(answer.as_mut().now_or_never(), Some(json!("client")));
}
