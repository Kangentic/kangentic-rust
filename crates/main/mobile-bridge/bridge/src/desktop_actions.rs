//! The real app behind the traits of [`phone_tasks`](crate::phone_tasks). Nothing is decided here.

use std::cell::Cell;
use std::future::{Future, ready};
use std::rc::Rc;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};

use futures_util::FutureExt;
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

/// The board, over the messages the windows send about tasks.
pub struct DesktopTasks {
    pub mover: TaskMover,
    pub starts: SessionStarts,
    pub pauses: SessionPauses,
    pub checkouts: Rc<GitDiffMessages>,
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

impl PhoneTasks for DesktopTasks {
    fn move_task(&self, asked: PhoneMove, on_committed: Box<dyn FnOnce()>) -> Work<()> {
        let on_committed = Cell::new(Some(on_committed));
        self.mover.move_task(MoveRequest {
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
        })
    }

    fn start(&self, project_id: &str, task_id: &str) -> Work<TaskStart> {
        let starts = self.starts.clone();
        let (project_id, task_id) = (project_id.to_owned(), task_id.to_owned());
        begun(async move {
            Ok(match starts.start(&project_id, &task_id).await? {
                session_start::TaskStart::Live => TaskStart {
                    outcome: StartSessionOutcome::Live,
                    settled: None,
                },
                session_start::TaskStart::Starting { settled } => TaskStart {
                    outcome: StartSessionOutcome::Starting,
                    settled: Some(settled),
                },
            })
        })
    }

    fn open(&self, project_id: &str, task_id: &str) -> Work<TaskStart> {
        let starts = self.starts.clone();
        let (project_id, task_id) = (project_id.to_owned(), task_id.to_owned());
        begun(async move {
            let (outcome, settled) = match starts.open(&project_id, &task_id).await {
                TaskOpen::NotEligible => (StartSessionOutcome::NotEligible, None),
                TaskOpen::Live => (StartSessionOutcome::Live, None),
                TaskOpen::Starting { settled } => (StartSessionOutcome::Starting, Some(settled)),
            };
            Ok(TaskStart {
                outcome,
                settled: settled.map(|settled| settled.map(Ok).boxed_local()),
            })
        })
    }

    fn pause(
        &self,
        project_id: &str,
        task_id: &str,
        on_accepted: Box<dyn FnOnce()>,
    ) -> Work<PauseOutcome> {
        let pauses = self.pauses.clone();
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
            Ok(match pauses.pause(&task_id, options).await? {
                service_app::PauseOutcome::NotLive => PauseOutcome::NotLive,
                service_app::PauseOutcome::Declined => PauseOutcome::Declined,
                service_app::PauseOutcome::Paused => PauseOutcome::Paused,
            })
        })
    }

    fn unsaved_in_worktree(
        &self,
        worktree: &str,
        probe: UnsavedWorkProbe,
    ) -> Work<GitPendingChangesResult> {
        let (checkouts, worktree) = (Rc::clone(&self.checkouts), worktree.to_owned());
        begun(async move {
            let options = probe_options(probe);
            Ok(checkouts.probe_pending_changes(&worktree, &options).await)
        })
    }

    fn unsaved_on_branch(
        &self,
        project_path: &str,
        branch: LocalBranch,
        probe: UnsavedWorkProbe,
    ) -> Work<GitPendingChangesResult> {
        let (checkouts, project_path) = (Rc::clone(&self.checkouts), project_path.to_owned());
        begun(async move {
            let options = probe_options(probe);
            Ok(checkouts
                .probe_kept_branch(&project_path, &branch, &options)
                .await)
        })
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
        let input = StartCommandTerminalInput {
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
        };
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
        let message = HoldTaskMessage {
            project_id: message.project_id,
            task_id: message.task_id,
            message: message.text,
            sent_to_session: message.sent_to_session,
            ..HoldTaskMessage::default()
        };
        Ok(match self.held.hold(&message, None)? {
            HoldOutcome::Held { .. } => Held::Kept,
            HoldOutcome::Refused { error } => Held::Refused { error },
        })
    }

    fn submit(&self, session_id: &str, text: &str, leading_packets: Vec<String>) -> Work<()> {
        let terminal = Rc::clone(&self.terminal);
        let (session_id, text) = (session_id.to_owned(), text.to_owned());
        let options = PasteOptions {
            source: Some(SOURCE.to_owned()),
            leading_packets,
            ..PasteOptions::default()
        };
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
    let native = facts.pasted_image_native_extensions;
    Some(PastedImageCapability {
        pasted_image_native_extensions: (!native.is_empty())
            .then(|| native.iter().copied().map(str::to_owned).collect()),
        pasted_image_reference_template: facts.pasted_image_reference_template.map(str::to_owned),
    })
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
            caller: Caller {
                is_phone: true,
                ..Caller::default()
            },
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
