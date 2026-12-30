//! The real app behind the traits of [`phone_tasks`](crate::phone_tasks). Nothing is decided here.

use std::cell::Cell;
use std::future::{Future, ready};
use std::rc::Rc;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_agent_commands::{Caller, CommandContext};
use kangentic_agent_common::agent::cli_target::{CliPlace, cli_path_for_target, place_from_stored};
use kangentic_agent_common::platform::Platform;
use kangentic_agent_core::project_context::{AppOfProject, ContextApp, ProjectContext};
use kangentic_agent_core::registry::AgentRegistry;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::outside::BoxError;
use kangentic_automations::held_messages::{HeldMessages, HoldOutcome, HoldTaskMessage};
use kangentic_git_worktrees::local_only_commits::LocalBranch;
use kangentic_ipc_handlers::command_terminals::{CommandTerminals, StartCommandTerminalInput};
use kangentic_ipc_helpers::app::OpenProject;
use kangentic_ipc_helpers::command_terminal_history::CommandTerminalHistory;
use kangentic_ipc_session_handlers::app_thread::{AppThread, app_thread};
use kangentic_ipc_task_handlers::app::Failure;
use kangentic_ipc_task_handlers::git_diff::{GitDiffMessages, ProbeOptions};
use kangentic_ipc_task_handlers::session_pause::{PauseOptions, SessionPauses};
use kangentic_ipc_task_handlers::session_start::{self, SessionStarts, TaskOpen};
use kangentic_ipc_task_handlers::task_move::{MoveOptions, MoveRequest, TaskMover};
use kangentic_mobile_bridge_relay::uploads::paste::{
    PastePlace, PasteSessions, Pasting, SessionPathContext,
};
use kangentic_protocol::wire::payloads::StartSessionOutcome;
use kangentic_pty_lifecycle::terminal_submit::{TerminalSubmit, TypedOrigin};
use kangentic_pty_sessions::manager::SessionManager;
use kangentic_pty_sessions::typing::paste_engine::{PasteEngine, PasteOnlyOptions, PasteOptions};
use kangentic_shared_domain::workflows::WorkflowMoveOrigin;
use kangentic_shared_types::{
    CommandTerminalHistoryEntry, GitPendingChangesResult, PastedImageCapability,
    SpawnTransientSessionInput, SpawnTransientSessionResult, StoredCliTarget,
};
use kangentic_workflows::agent_app::Background;
use kangentic_workflows::service_app;
use tokio::sync::oneshot;

use crate::app::Asked;
use crate::phone_tasks::{
    Held, MessageToHold, PauseOutcome, PhoneMessages, PhoneMove, PhoneTasks, PhoneTerminals,
    PhoneTools, TaskStart, ToolCall, ToolRun, UnsavedWorkProbe, Work,
};

/// Who types, for the log of the terminal.
const SOURCE: &str = "mobile-bridge";

/// Work whose first part is done now, as when an `async` function of the original is called.
fn begun<Answer: 'static>(work: impl Future<Output = Asked<Answer>> + 'static) -> Work<Answer> {
    let mut work = work.boxed_local();
    // Whoever waits for the rest polls it again, which is when it learns whom to wake.
    match work.poll_unpin(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(answer) => ready(answer).boxed_local(),
        Poll::Pending => work,
    }
}

/// A phone's move of a card, as the windows' message about a move takes it.
fn move_request(asked: PhoneMove, on_committed: Box<dyn FnOnce()>) -> MoveRequest {
    let on_committed = Cell::new(Some(on_committed));
    MoveRequest {
        input: asked.input,
        origin: WorkflowMoveOrigin::Mobile,
        project_id: Some(asked.project_id),
        project_path: Some(Some(asked.project_path)),
        options: MoveOptions {
            on_committed: Some(Rc::new(move || {
                if let Some(on_committed) = on_committed.take() {
                    on_committed();
                }
                Ok(())
            })),
            ..MoveOptions::default()
        },
    }
}

/// A Command Terminal that a phone starts. Nobody is at the desk.
fn phone_terminal(project_id: &str, agent_session_id: Option<&str>) -> StartCommandTerminalInput {
    StartCommandTerminalInput {
        asked: SpawnTransientSessionInput {
            project_id: project_id.to_owned(),
            board_prompt_id: None,
            slot: None,
            branch: None,
            cols: None,
            rows: None,
            resume_agent_session_id: agent_session_id.map(str::to_owned),
        },
        unattended: true,
    }
}

fn message_to_hold(message: MessageToHold) -> HoldTaskMessage {
    HoldTaskMessage {
        project_id: message.project_id,
        task_id: message.task_id,
        message: message.text,
        sent_to_session: message.sent_to_session,
        ..HoldTaskMessage::default()
    }
}

fn held_of(outcome: HoldOutcome) -> Held {
    match outcome {
        HoldOutcome::Held { .. } => Held::Kept,
        HoldOutcome::Refused { error } => Held::Refused { error },
    }
}

/// How the text of a phone is submitted: the pasted files go first.
fn submit_options(leading_packets: Vec<String>) -> PasteOptions {
    PasteOptions {
        source: Some(SOURCE.to_owned()),
        leading_packets,
        ..PasteOptions::default()
    }
}

/// A command that a phone runs is no agent's.
fn phone_caller() -> Caller {
    Caller {
        is_phone: true,
        ..Caller::default()
    }
}

/// A start that was asked for, as the phone is told of it.
fn started(start: session_start::TaskStart) -> TaskStart {
    match start {
        session_start::TaskStart::Live => TaskStart {
            outcome: StartSessionOutcome::Live,
            settled: None,
        },
        session_start::TaskStart::Starting { settled } => TaskStart {
            outcome: StartSessionOutcome::Starting,
            settled: Some(settled),
        },
    }
}

/// The same for a task that was opened. Its start tells of no failure.
fn opened(open: TaskOpen) -> TaskStart {
    let (outcome, settled) = match open {
        TaskOpen::NotEligible => (StartSessionOutcome::NotEligible, None),
        TaskOpen::Live => (StartSessionOutcome::Live, None),
        TaskOpen::Starting { settled } => (StartSessionOutcome::Starting, Some(settled)),
    };
    TaskStart {
        outcome,
        settled: settled.map(|settled| settled.map(Ok).boxed_local()),
    }
}

fn paused(outcome: service_app::PauseOutcome) -> PauseOutcome {
    match outcome {
        service_app::PauseOutcome::NotLive => PauseOutcome::NotLive,
        service_app::PauseOutcome::Declined => PauseOutcome::Declined,
        service_app::PauseOutcome::Paused => PauseOutcome::Paused,
    }
}

/// The board, over the messages the windows send about tasks.
pub struct DesktopTasks {
    pub mover: TaskMover,
    pub starts: SessionStarts,
    pub pauses: SessionPauses,
    pub checkouts: Rc<GitDiffMessages>,
}

/// A phone's pause of a task of the project it names, which need not be the one the desktop shows.
pub(crate) fn pause_for_phone(
    pauses: SessionPauses,
    project_id: &str,
    task_id: &str,
    on_accepted: Box<dyn FnOnce()>,
) -> Work<PauseOutcome> {
    let (project_id, task_id) = (project_id.to_owned(), task_id.to_owned());
    begun(async move {
        let options = PauseOptions {
            project_id: Some(&project_id),
            on_accepted: Some(Box::new(move || {
                on_accepted();
                Ok(())
            })),
            ..PauseOptions::default()
        };
        Ok(paused(pauses.pause(&task_id, options).await?))
    })
}

/// A phone gives no password, so git never asks for one.
fn probe_options(probe: UnsavedWorkProbe) -> ProbeOptions {
    let options = ProbeOptions {
        auto_cleanup: probe.auto_cleanup,
        owner: probe.owner,
        non_interactive: true,
        ..ProbeOptions::default()
    };
    let Some(pull_request) = probe.pull_request else {
        return options;
    };
    ProbeOptions {
        pr_number: pull_request.number,
        pr_state: pull_request.state.and_then(|state| state.known()),
        pr_url: pull_request.url,
        pr_head_shas: pull_request.head_shas,
        ..options
    }
}

/// The starts of the desktop, asked for one task of one project.
pub(crate) trait TaskStarts {
    fn start_task<'call>(
        &'call self,
        project_id: &'call str,
        task_id: &'call str,
    ) -> LocalBoxFuture<'call, Result<session_start::TaskStart, Failure>>;

    fn open_task<'call>(
        &'call self,
        project_id: &'call str,
        task_id: &'call str,
    ) -> LocalBoxFuture<'call, TaskOpen>;
}

impl TaskStarts for SessionStarts {
    fn start_task<'call>(
        &'call self,
        project_id: &'call str,
        task_id: &'call str,
    ) -> LocalBoxFuture<'call, Result<session_start::TaskStart, Failure>> {
        self.start(project_id, task_id).boxed_local()
    }

    fn open_task<'call>(
        &'call self,
        project_id: &'call str,
        task_id: &'call str,
    ) -> LocalBoxFuture<'call, TaskOpen> {
        self.open(project_id, task_id).boxed_local()
    }
}

/// What the desktop finds would be lost with a checkout.
pub(crate) trait UnsavedLooks {
    fn in_worktree<'call>(
        &'call self,
        worktree: &'call str,
        options: &'call ProbeOptions,
    ) -> LocalBoxFuture<'call, GitPendingChangesResult>;

    fn on_branch<'call>(
        &'call self,
        project_path: &'call str,
        branch: &'call LocalBranch,
        options: &'call ProbeOptions,
    ) -> LocalBoxFuture<'call, GitPendingChangesResult>;
}

impl UnsavedLooks for GitDiffMessages {
    fn in_worktree<'call>(
        &'call self,
        worktree: &'call str,
        options: &'call ProbeOptions,
    ) -> LocalBoxFuture<'call, GitPendingChangesResult> {
        self.probe_pending_changes(worktree, options).boxed_local()
    }

    fn on_branch<'call>(
        &'call self,
        project_path: &'call str,
        branch: &'call LocalBranch,
        options: &'call ProbeOptions,
    ) -> LocalBoxFuture<'call, GitPendingChangesResult> {
        self.probe_kept_branch(project_path, branch, options)
            .boxed_local()
    }
}

pub(crate) fn start_for_phone(
    starts: impl TaskStarts + 'static,
    project_id: &str,
    task_id: &str,
) -> Work<TaskStart> {
    let (project_id, task_id) = (project_id.to_owned(), task_id.to_owned());
    begun(async move { Ok(started(starts.start_task(&project_id, &task_id).await?)) })
}

pub(crate) fn open_for_phone(
    starts: impl TaskStarts + 'static,
    project_id: &str,
    task_id: &str,
) -> Work<TaskStart> {
    let (project_id, task_id) = (project_id.to_owned(), task_id.to_owned());
    begun(async move { Ok(opened(starts.open_task(&project_id, &task_id).await)) })
}

pub(crate) fn unsaved_in_worktree_for_phone(
    looks: Rc<impl UnsavedLooks + 'static>,
    worktree: &str,
    probe: UnsavedWorkProbe,
) -> Work<GitPendingChangesResult> {
    let worktree = worktree.to_owned();
    begun(async move {
        let options = probe_options(probe);
        Ok(looks.in_worktree(&worktree, &options).await)
    })
}

pub(crate) fn unsaved_on_branch_for_phone(
    looks: Rc<impl UnsavedLooks + 'static>,
    project_path: &str,
    branch: LocalBranch,
    probe: UnsavedWorkProbe,
) -> Work<GitPendingChangesResult> {
    let project_path = project_path.to_owned();
    begun(async move {
        let options = probe_options(probe);
        Ok(looks.on_branch(&project_path, &branch, &options).await)
    })
}

impl PhoneTasks for DesktopTasks {
    fn move_task(&self, asked: PhoneMove, on_committed: Box<dyn FnOnce()>) -> Work<()> {
        self.mover.move_task(move_request(asked, on_committed))
    }

    fn start(&self, project_id: &str, task_id: &str) -> Work<TaskStart> {
        start_for_phone(self.starts.clone(), project_id, task_id)
    }

    fn open(&self, project_id: &str, task_id: &str) -> Work<TaskStart> {
        open_for_phone(self.starts.clone(), project_id, task_id)
    }

    fn pause(
        &self,
        project_id: &str,
        task_id: &str,
        on_accepted: Box<dyn FnOnce()>,
    ) -> Work<PauseOutcome> {
        pause_for_phone(self.pauses.clone(), project_id, task_id, on_accepted)
    }

    fn unsaved_in_worktree(
        &self,
        worktree: &str,
        probe: UnsavedWorkProbe,
    ) -> Work<GitPendingChangesResult> {
        unsaved_in_worktree_for_phone(Rc::clone(&self.checkouts), worktree, probe)
    }

    fn unsaved_on_branch(
        &self,
        project_path: &str,
        branch: LocalBranch,
        probe: UnsavedWorkProbe,
    ) -> Work<GitPendingChangesResult> {
        unsaved_on_branch_for_phone(Rc::clone(&self.checkouts), project_path, branch, probe)
    }
}

pub struct DesktopTerminals {
    pub terminals: Rc<CommandTerminals>,
    pub history: Rc<CommandTerminalHistory>,
}

impl PhoneTerminals for DesktopTerminals {
    fn start(
        &self,
        project_id: &str,
        agent_session_id: Option<&str>,
    ) -> Work<SpawnTransientSessionResult> {
        let terminals = Rc::clone(&self.terminals);
        let input = phone_terminal(project_id, agent_session_id);
        begun(async move { terminals.start(input, None).await })
    }

    fn earlier(&self, project_id: &str) -> Work<Vec<CommandTerminalHistoryEntry>> {
        let (history, project_id) = (Rc::clone(&self.history), project_id.to_owned());
        begun(async move { history.list(&project_id).await })
    }
}

pub struct DesktopMessages {
    pub held: Rc<HeldMessages>,
    pub terminal: Rc<TerminalSubmit<PasteEngine>>,
}

impl PhoneMessages for DesktopMessages {
    fn hold(&self, message: MessageToHold) -> Asked<Held> {
        let message = message_to_hold(message);
        Ok(held_of(self.held.hold(&message, None)?))
    }

    fn submit(&self, session_id: &str, text: &str, leading_packets: Vec<String>) -> Work<()> {
        let terminal = Rc::clone(&self.terminal);
        let (session_id, text) = (session_id.to_owned(), text.to_owned());
        let options = submit_options(leading_packets);
        begun(async move {
            let submitted =
                terminal.submit_content(&session_id, &text, TypedOrigin::Person, options);
            Ok(submitted.await.map_err(Caught::from)?)
        })
    }
}

/// What an agent's CLI does with a pasted image. `None` for an agent nobody knows.
fn pasted_images_of(agents: &AgentRegistry, agent: &str) -> Option<PastedImageCapability> {
    let facts = agents.get(agent)?.facts();
    Some(paste_capability(
        facts.pasted_image_native_extensions,
        facts.pasted_image_reference_template,
    ))
}

/// An agent that names no kind of picture says nothing about them.
fn paste_capability(native: &[&str], template: Option<&str>) -> PastedImageCapability {
    PastedImageCapability {
        pasted_image_native_extensions: (!native.is_empty())
            .then(|| native.iter().copied().map(str::to_owned).collect()),
        pasted_image_reference_template: template.map(str::to_owned),
    }
}

struct PasteParts {
    sessions: Rc<SessionManager>,
    terminal: Rc<TerminalSubmit<PasteEngine>>,
    agents: Arc<AgentRegistry>,
    background: Rc<dyn Background>,
}

/// The sessions, for the upload code, which runs on any thread.
pub struct DesktopPaste {
    thread: AppThread<PasteParts>,
    /// The handle does not keep them alive, so whoever makes this does.
    _parts: PartsKept,
}

/// Holds the parts on their own thread until the last handle is gone.
struct PartsKept(
    #[expect(dead_code, reason = "dropping it ends the work that holds the parts")]
    oneshot::Sender<()>,
);

impl DesktopPaste {
    /// Call it on the thread of the sessions.
    #[must_use]
    pub fn new(
        sessions: Rc<SessionManager>,
        terminal: Rc<TerminalSubmit<PasteEngine>>,
        agents: Arc<AgentRegistry>,
        background: Rc<dyn Background>,
    ) -> Self {
        let runs = Rc::clone(&background);
        let parts = Rc::new(PasteParts {
            sessions,
            terminal,
            agents,
            background,
        });
        let (thread, asked) = app_thread();
        runs.spawn(asked.serve(&parts).boxed_local());
        let (kept, dropped) = oneshot::channel();
        runs.spawn(
            async move {
                // It never gets a message, only its end.
                dropped.await.ok();
                drop(parts);
            }
            .boxed_local(),
        );
        Self {
            thread,
            _parts: PartsKept(kept),
        }
    }
}

impl PasteSessions for DesktopPaste {
    fn permission_prompt_open(&self, session_id: &str) -> bool {
        let session_id = session_id.to_owned();
        let asked = self
            .thread
            .ask(move |parts| parts.sessions.permission_prompt_open(&session_id));
        asked.unwrap_or(false)
    }

    fn bracketed_paste_mode(&self, session_id: &str) -> Option<bool> {
        let session_id = session_id.to_owned();
        self.thread
            .ask(move |parts| parts.sessions.bracketed_paste_mode(&session_id))?
    }

    fn path_context(&self, session_id: &str) -> Option<SessionPathContext> {
        let session_id = session_id.to_owned();
        self.thread.ask(move |parts| {
            let context = parts.sessions.path_context(&session_id)?;
            Some(SessionPathContext {
                shell: context.shell,
                cli_target: context.cli_target,
            })
        })?
    }

    fn pasted_images(&self, session_id: &str) -> Option<PastedImageCapability> {
        let session_id = session_id.to_owned();
        self.thread.ask(move |parts| {
            let agent = parts.sessions.sessions().session_agent_name(&session_id)?;
            pasted_images_of(&parts.agents, &agent)
        })?
    }

    fn place_from_stored(&self, target: &StoredCliTarget) -> Option<PastePlace> {
        Some(match place_from_stored(target)? {
            CliPlace::Ssh(place) => PastePlace::Ssh {
                shell_name: place.shell_name,
            },
            CliPlace::Wsl(_) => PastePlace::Wsl,
        })
    }

    fn path_in_wsl(&self, local_path: &str, target: &StoredCliTarget) -> String {
        cli_path_for_target(
            local_path,
            place_from_stored(target).as_ref(),
            Platform::current(),
        )
    }

    fn paste_content(&self, session_id: &str, packets: Vec<String>) -> Pasting {
        let session_id = session_id.to_owned();
        let (end, ended) = oneshot::channel();
        let asked = self.thread.ask(move |parts| {
            let terminal = Rc::clone(&parts.terminal);
            parts.background.spawn(
                async move {
                    let options = PasteOnlyOptions {
                        source: Some(SOURCE.to_owned()),
                        ..PasteOnlyOptions::default()
                    };
                    let pasted = terminal.paste_content(&session_id, &packets, options).await;
                    // Nobody waits for it when the phone's request is gone.
                    end.send(pasted.map_err(Caught::from)).ok();
                }
                .boxed_local(),
            );
        });
        Box::pin(async move {
            if asked.is_none() {
                return Err(BoxError::from("the app is closing"));
            }
            Ok(ended.await??)
        })
    }
}

pub struct DesktopTools {
    pub open: Rc<dyn OpenProject>,
    pub contexts: ContextApp,
    /// The same as the tool server has.
    pub app_of: AppOfProject,
}

impl PhoneTools for DesktopTools {
    fn open_project(&self) -> Option<String> {
        self.open.id()
    }

    fn of_project(&self, project_id: &str) -> Asked<Option<ToolRun>> {
        let Some(project) = ProjectContext::of(self.contexts.clone(), project_id)? else {
            return Ok(None);
        };
        let mut context = CommandContext {
            project_id: project_id.to_owned(),
            app: (self.app_of)(project),
            caller: phone_caller(),
        };
        let run = move |call: ToolCall| -> Work<_> {
            context.caller.staged_attachments = call.attachments.into();
            async move {
                match kangentic_agent_commands::run(&call.tool, &call.params, &context).await {
                    Some(response) => Ok(response?),
                    // The list of what a phone may use has only commands that are there.
                    None => Err(Caught::named(
                        "TypeError",
                        "commandHandlers[tool] is not a function",
                    )
                    .into()),
                }
            }
            .boxed_local()
        };
        Ok(Some(Box::new(run)))
    }
}

#[cfg(test)]
mod tests {
    use std::task::{Context, Poll, Waker};

    use kangentic_agent_core::adapter::AgentFacts;
    use kangentic_git_worktrees::remote_worktree::WorktreeOwner;
    use kangentic_shared_types::{Number, OrUnknown, PRState, TaskMoveInput};
    use serde_json::json;

    use self::stand_in::{StandIn, plain_facts};
    use super::*;
    use crate::phone_tasks::LinkedPullRequest;

    #[path = "../../../../../agent/core/tests/agents/stand_in.rs"]
    #[expect(dead_code, reason = "these tests need less of it")]
    mod stand_in;

    fn owner() -> WorktreeOwner {
        WorktreeOwner {
            id: "task-1".to_owned(),
            branch: Some("task/one".to_owned()),
        }
    }

    #[test]
    fn a_phone_never_has_git_ask_for_a_password() {
        let options = probe_options(UnsavedWorkProbe {
            owner: Some(owner()),
            auto_cleanup: Some(false),
            pull_request: None,
        });
        assert!(options.non_interactive);
        assert_eq!(options.owner, Some(owner()));
        assert_eq!(options.auto_cleanup, Some(false));
        assert_eq!(options.pr_number, None);
        assert!(options.pr_head_shas.is_empty());
    }

    /// The commits of a merged pull request are safe, so a phone is not warned of them.
    #[test]
    fn the_look_for_unsaved_work_knows_the_pull_request_of_the_task() {
        let options = probe_options(UnsavedWorkProbe {
            owner: None,
            auto_cleanup: Some(true),
            pull_request: Some(LinkedPullRequest {
                number: Some(Number::new(12.0)),
                state: Some(OrUnknown::Known(PRState::Merged)),
                url: Some("https://example.com/pull/12".to_owned()),
                head_shas: vec!["abc".to_owned()],
            }),
        });
        assert!(options.non_interactive);
        assert_eq!(options.auto_cleanup, Some(true));
        assert_eq!(options.pr_number, Some(Number::new(12.0)));
        assert_eq!(options.pr_state, Some(PRState::Merged));
        assert_eq!(
            options.pr_url.as_deref(),
            Some("https://example.com/pull/12")
        );
        assert_eq!(options.pr_head_shas, ["abc"]);
    }

    /// A phone's request is under way when it is made, as a call of an `async` function of the original is.
    #[test]
    fn work_begins_when_it_is_asked_for() {
        let (done, mut heard) = oneshot::channel::<u32>();
        let ran = Rc::new(Cell::new(0));
        let counted = Rc::clone(&ran);
        let now = begun(async move {
            counted.set(counted.get() + 1);
            Ok(7)
        });
        assert_eq!(ran.get(), 1, "it ran before anybody waited");
        assert!(matches!(now.now_or_never(), Some(Ok(7))));

        let counted = Rc::clone(&ran);
        let mut later = begun(async move {
            counted.set(counted.get() + 1);
            Ok((&mut heard).await.unwrap_or_default())
        });
        assert_eq!(ran.get(), 2);
        let mut context = Context::from_waker(Waker::noop());
        assert!(later.poll_unpin(&mut context).is_pending());
        done.send(3).unwrap();
        assert!(matches!(later.poll_unpin(&mut context), Poll::Ready(Ok(3))));
    }

    /// The move is the phone's, on the project the phone named, and the phone hears of it once.
    #[test]
    fn a_move_from_a_phone_is_recorded_as_the_phones_on_its_own_project() {
        let input = TaskMoveInput {
            task_id: "task-1".to_owned(),
            target_swimlane_id: "column-2".to_owned(),
            target_position: Some(Number::new(3.0)),
        };
        let heard = Rc::new(Cell::new(0));
        let counted = Rc::clone(&heard);
        let request = move_request(
            PhoneMove {
                input: input.clone(),
                project_id: "project-9".to_owned(),
                project_path: "/work/nine".to_owned(),
            },
            Box::new(move || counted.set(counted.get() + 1)),
        );
        assert_eq!(request.input, input);
        assert!(request.origin == WorkflowMoveOrigin::Mobile);
        assert_eq!(request.project_id.as_deref(), Some("project-9"));
        assert_eq!(request.project_path, Some(Some("/work/nine".to_owned())));
        assert_eq!(heard.get(), 0, "nothing is on the board yet");
        let on_committed = request.options.on_committed.unwrap();
        assert!(on_committed().is_ok());
        assert!(on_committed().is_ok());
        assert_eq!(heard.get(), 1);
    }

    #[test]
    fn a_terminal_from_a_phone_is_started_as_one_that_nobody_watches() {
        let input = phone_terminal("project-9", Some("conversation-4"));
        assert!(input.unattended);
        assert_eq!(input.project_id, "project-9");
        assert_eq!(
            input.resume_agent_session_id.as_deref(),
            Some("conversation-4")
        );
        assert!(
            input.branch.is_none(),
            "a phone names no branch, so the project's base is taken"
        );
        assert!(phone_terminal("p", None).resume_agent_session_id.is_none());
    }

    /// An agent that says nothing of pictures is another case than one that nobody knows.
    #[test]
    fn only_an_agent_of_the_app_says_what_it_does_with_a_pasted_picture() {
        let mut agents = AgentRegistry::default();
        let facts = AgentFacts {
            pasted_image_native_extensions: &["png"],
            pasted_image_reference_template: Some("@{path}"),
            ..plain_facts("painter")
        };
        agents.register(StandIn::new(facts, None, &Arc::default()));
        agents.register(StandIn::new(plain_facts("writer"), None, &Arc::default()));
        let painter = pasted_images_of(&agents, "painter").unwrap();
        assert_eq!(
            painter.pasted_image_native_extensions,
            Some(vec!["png".to_owned()])
        );
        assert_eq!(
            painter.pasted_image_reference_template.as_deref(),
            Some("@{path}")
        );
        let writer = pasted_images_of(&agents, "writer").unwrap();
        assert_eq!(writer.pasted_image_native_extensions, None);
        assert_eq!(writer.pasted_image_reference_template, None);
        assert!(pasted_images_of(&agents, "nobody").is_none());
    }

    #[test]
    fn a_message_is_held_for_the_task_it_was_written_to() {
        let message = message_to_hold(MessageToHold {
            project_id: "project-9".to_owned(),
            task_id: "task-1".to_owned(),
            text: "run the tests".to_owned(),
            sent_to_session: Some("session-3".to_owned()),
        });
        assert_eq!(message.project_id, "project-9");
        assert_eq!(message.task_id, "task-1");
        assert_eq!(message.message, "run the tests");
        assert_eq!(message.sent_to_session.as_deref(), Some("session-3"));
        assert!(!message.template, "a person's words are not filled in");
    }

    /// A phone waits for a start that is under way, and hears of its failure.
    #[test]
    fn a_phone_is_told_whether_its_start_is_under_way_and_how_it_ends() {
        let live = started(session_start::TaskStart::Live);
        assert!(live.outcome == StartSessionOutcome::Live && live.settled.is_none());
        let fails = ready(Err(Caught::named("Error", "no shell").into())).boxed_local();
        let starting = started(session_start::TaskStart::Starting { settled: fails });
        assert!(starting.outcome == StartSessionOutcome::Starting);
        let end = starting.settled.unwrap().now_or_never().unwrap();
        assert_eq!(end.unwrap_err().to_string(), "no shell");

        for (open, outcome) in [
            (TaskOpen::NotEligible, StartSessionOutcome::NotEligible),
            (TaskOpen::Live, StartSessionOutcome::Live),
        ] {
            let told = opened(open);
            assert!(told.outcome == outcome && told.settled.is_none());
        }
        let settled = ready(()).boxed_local();
        let starting = opened(TaskOpen::Starting { settled });
        assert!(starting.outcome == StartSessionOutcome::Starting);
        let end = starting.settled.unwrap().now_or_never().unwrap();
        assert!(end.is_ok());
    }

    #[test]
    fn a_phone_is_told_what_came_of_its_pause() {
        let told = [
            (service_app::PauseOutcome::Paused, PauseOutcome::Paused),
            (service_app::PauseOutcome::NotLive, PauseOutcome::NotLive),
            (service_app::PauseOutcome::Declined, PauseOutcome::Declined),
        ];
        for (outcome, phone) in told {
            assert_eq!(paused(outcome), phone);
        }
    }

    /// A message that is not held has to reach the phone as refused, with why.
    #[test]
    fn a_message_that_is_not_held_is_not_told_as_kept() {
        let kept = HoldOutcome::Held {
            display_id: Number::new(4.0),
            row_id: "row-1".to_owned(),
        };
        assert_eq!(held_of(kept), Held::Kept);
        let refused = HoldOutcome::Refused {
            error: "the task is done".to_owned(),
        };
        assert_eq!(
            held_of(refused),
            Held::Refused {
                error: "the task is done".to_owned()
            }
        );
    }

    #[test]
    fn what_an_agent_does_with_a_pasted_picture_reaches_the_paste() {
        let capability = paste_capability(&[".png"], Some("@{path}"));
        let native = capability.pasted_image_native_extensions;
        assert_eq!(native, Some(vec![".png".to_owned()]));
        let template = capability.pasted_image_reference_template;
        assert_eq!(template.as_deref(), Some("@{path}"));
        let none = paste_capability(&[], None);
        assert!(none.pasted_image_native_extensions.is_none());
        assert!(none.pasted_image_reference_template.is_none());
    }

    #[test]
    fn a_phones_files_are_submitted_ahead_of_its_text() {
        let options = submit_options(vec!["/a.png ".to_owned()]);
        assert_eq!(options.leading_packets, ["/a.png "]);
        assert_eq!(options.source.as_deref(), Some("mobile-bridge"));
    }

    /// The tools that only an agent or the desk may use look at these.
    #[test]
    fn a_command_from_a_phone_is_no_agents() {
        let caller = phone_caller();
        assert!(caller.is_phone);
        assert!(!caller.is_agent);
        assert!(caller.task_id.is_none() && caller.session_id.is_none());
    }

    /// The sessions are gone when the app closes, and whoever pasted must not hear that the files arrived.
    #[test]
    fn a_paste_while_the_app_closes_is_not_told_as_done() {
        // Nothing serves this handle, as after the app is gone.
        let paste = DesktopPaste {
            thread: app_thread().0,
            _parts: PartsKept(oneshot::channel().0),
        };
        let pasted = paste.paste_content("s1", vec!["/a.png".to_owned()]);
        let error = pasted.now_or_never().unwrap().unwrap_err();
        assert_eq!(error.to_string(), "the app is closing");
        assert_eq!(paste.bracketed_paste_mode("s1"), None);
        assert!(paste.path_context("s1").is_none());
        assert!(paste.pasted_images("s1").is_none());
        assert!(!paste.permission_prompt_open("s1"));
    }

    /// An agent in WSL or on a host has to be told a path that it can open.
    #[test]
    fn a_recorded_place_says_how_a_file_is_named_to_its_agent() {
        let paste = DesktopPaste {
            thread: app_thread().0,
            _parts: PartsKept(oneshot::channel().0),
        };
        let wsl: StoredCliTarget =
            serde_json::from_value(json!({
                "kind": "wsl", "distro": "Ubuntu", "homeUnc": r"\\wsl$\Ubuntu\home\dev", "uncRoot": r"\\wsl$\Ubuntu",
            }))
            .unwrap();
        let ssh: StoredCliTarget = serde_json::from_value(json!({
            "kind": "ssh", "hostId": "h1", "home": "/home/dev", "shellName": "fish",
            "localHome": "", "roots": [],
        }))
        .unwrap();
        assert!(matches!(
            paste.place_from_stored(&wsl),
            Some(PastePlace::Wsl)
        ));
        assert_eq!(
            paste.place_from_stored(&ssh),
            Some(PastePlace::Ssh {
                shell_name: "fish".to_owned()
            })
        );
        assert_eq!(
            paste.path_in_wsl(r"C:\Users\dev\shot.png", &wsl),
            "/mnt/c/Users/dev/shot.png"
        );
    }
}
