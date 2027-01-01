//! The start of a task's agent in its column, with the column's rows around it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, Shared};
use kangentic_agent_launch::prompt::interpolate_task_template;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::umami::UmamiProps;
use kangentic_automations::held_messages::{HeldClaim, OpeningMessage};
use kangentic_automations::turn_end::turn_app::AgentMessage;
use kangentic_automations::turn_end::{RecapKind, TurnOfSession};
use kangentic_automations::{
    AbortController, AgentStartReport, Call, FirstMessageGate, MessageDelivery, PendingPrompt,
    StartAgent,
};
use kangentic_db_repositories::{IsolatedRunRecord, OwedMessage};
use kangentic_diagnostics::logs::project_log::carry_project_log;
use kangentic_git_core::worktree::worktree_head::CommitsSince;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    AutoCommandMode, AutomationConfig, AutomationTrigger, LaunchStartPath, OrUnknown,
    SessionRecord, SessionStatus, Task,
};
use kangentic_transition_engine::main_thread::MainThread;
use kangentic_transition_engine::messages::terminal_submit_scheduler::{
    InjectionReport, ReportOutcome,
};
use kangentic_transition_engine::resume::return_recap::{
    RETURN_RECAP_BUDGET, RETURN_RECAP_REPLY_TIMEOUT, RETURN_RECAP_TURN_WAIT, ReturnRecapFacts,
    ReturnRecapOpening, ReturnRecapSources, format_return_recap, gather_return_recap,
    main_conversation_left_at, return_recap_opening_for, within_budget,
};
use kangentic_transition_engine::sessions::session_isolation::{
    resolve_force_fresh, resolve_isolated_swimlane_id,
};
use kangentic_transition_engine::spawn::spawn_intent::is_resume_eligible;
use kangentic_transition_engine::spawn::spawn_preamble::SpawnPreambleProjectDefaults;
use kangentic_transition_engine::transition_engine::{
    GroupColumns, GroupOptions, SpawnOverrides, StartOptions,
};

use super::FinalReplies;
use super::engine::{ProjectEngine, RowOptions};
use super::lane::{can_follow_template, resolve_spawn_overrides};
use super::spawn::{AgentSpawns, CommitReads, HeldState, SpawnRequest, Stop};
use crate::agents::spawn_failure::{PreflightFailure, SpawnFailureStep, is_abort};
use crate::app::Failure;
use crate::messages::auto_command_outcome::MessagedTask;
use crate::messages::owed_message_delivery::{OnMessageOutcome, sent_report};
use crate::projects::project_repos::{ProjectRepos, Repos};

/// What a row's run says of a message that waits with its agent.
pub const QUEUED_WITH_THE_AGENT: &str =
    "Queued. It goes with the agent, which starts when the column has room.";
const EXPIRED_CONVERSATION_SKIP_REASON: &str = "Not sent. The agent's conversation had expired, so it started a \
                                                new one from a recap and is waiting for you.";

/// Ready once what goes first is over. `false` when it did not land.
pub(super) type Gate = Shared<LocalBoxFuture<'static, bool>>;

/// Sends a message: whether its agent has just started, and the session when that may be another one by now.
type Send = Box<dyn FnOnce(bool, Option<String>) -> Result<(), Failure>>;
type Dropped = Box<dyn FnOnce() -> Result<(), Failure>>;

/// One start. The original keeps all this in variables that its inner functions share.
pub(super) struct SpawnRun {
    pub(super) app: AgentSpawns,
    pub(super) request: Rc<SpawnRequest>,
    pub(super) engine: ProjectEngine,
    pub(super) project: Option<SpawnPreambleProjectDefaults>,
    pub(super) target_agent: String,
    pub(super) is_handoff: bool,
    pub(super) gate: FirstMessageGate,
    pub(super) stop: Stop,
    pub(super) held: Rc<HeldState>,
    /// The held messages go with the next message, because the opening had no room for them.
    pub(super) joins_next_message: Cell<bool>,
    /// The held messages go out after the turn of the message before them.
    pub(super) goes_after_lead_turn: Cell<bool>,
    pub(super) has_started: Cell<bool>,
    /// What the conversation should go on with, while it is not sent.
    pub(super) continuation: RefCell<Option<String>>,
    /// A recap that is not sent, and goes before the next message.
    pub(super) recap: RefCell<Option<String>>,
    /// What every later message waits for.
    pub(super) recap_turn: RefCell<Option<Gate>>,
    pub(super) deferred_opening: RefCell<Option<Gate>>,
    /// `pendingTaskOverride`: the task's own command, while it is not sent. It goes in place of a row's message.
    pub(super) task_command: RefCell<Option<String>>,
    /// `promptTakenFromRow`: the message of a row that went out as the opening.
    pub(super) taken_from_row: RefCell<Option<String>>,
    pub(super) legacy_report: RefCell<Option<AgentStartReport>>,
}

/// What the agent opens on.
struct Opening {
    template: Option<String>,
    message: OpeningMessage,
    /// What the task's own conversation is told of the columns it was away in.
    recap: Option<(String, ReturnRecapOpening)>,
    continuation: Option<String>,
    command_before: Option<String>,
    takes_prompt_slot: bool,
    is_prompt_slot_open: bool,
    may_follow_template: bool,
    is_held_in_prompt: bool,
}

impl Opening {
    fn defers_lead(&self) -> bool {
        matches!(self.recap, Some((_, ReturnRecapOpening::BeforeCommand)))
    }
}

struct RecapSources {
    commits: Rc<dyn CommitReads>,
    replies: Rc<dyn FinalReplies>,
    repos: ProjectRepos,
    project_id: String,
}

impl ReturnRecapSources for RecapSources {
    fn commits_since(
        &self,
        cwd: &str,
        from_sha: &str,
        limit: u32,
    ) -> LocalBoxFuture<'static, Result<Option<CommitsSince>, Caught>> {
        let commits = self.commits.since(cwd, from_sha, limit);
        Box::pin(async move { Ok(commits.await) })
    }

    fn final_reply(
        &self,
        run: &IsolatedRunRecord,
    ) -> LocalBoxFuture<'static, Result<Option<String>, Caught>> {
        let turn = TurnOfSession {
            project_id: self.project_id.clone(),
            session_id: run.id.clone(),
            agent_session_id: run.agent_session_id.clone(),
            transcript_anchor: None,
        };
        let reply = self
            .replies
            .read(turn, RETURN_RECAP_REPLY_TIMEOUT.as_secs_f64() * 1000.0);
        Box::pin(async move { Ok(reply.await) })
    }

    fn column_name(&self, swimlane_id: &str) -> Option<String> {
        let repos = self.repos.kept(&self.project_id).ok()?;
        let column = repos.swimlanes().get_by_id(swimlane_id).ok()??;
        Some(column.name)
    }
}

/// A message after a turn. Whichever comes first, the end of the turn or the task that moves on, takes it.
struct Waiting {
    send: Send,
    dropped: Dropped,
}

pub(super) fn was_delivered(report: &InjectionReport) -> bool {
    matches!(
        report.outcome,
        ReportOutcome::Confirmed | ReportOutcome::Unconfirmed
    )
}

impl SpawnRun {
    pub(super) fn repos(&self) -> Result<Repos<'_>, Failure> {
        self.app.engines.repos.kept(&self.request.project_id)
    }

    pub(super) fn task_now(&self) -> Result<Option<Task>, Failure> {
        Ok(self.repos()?.tasks().get_by_id(&self.request.task.id)?)
    }

    pub(super) fn session_now(&self) -> Result<Option<String>, Failure> {
        let task = self.task_now()?;
        Ok(task
            .and_then(|task| task.session_id)
            .filter(|session_id| !session_id.is_empty()))
    }

    pub(super) fn status_of(&self, session_id: &str) -> Option<SessionStatus> {
        self.app
            .sessions
            .get(session_id)
            .map(|session| session.status)
    }

    pub(super) fn overrides_for(&self, task: &Task) -> SpawnOverrides {
        let resolved =
            resolve_spawn_overrides(task, Some(&self.request.to_lane), self.project.as_ref());
        SpawnOverrides {
            agent: Some(resolved.agent),
            model: resolved.model,
            effort: resolved.effort,
            isolated_swimlane_id: resolved.isolated_swimlane_id,
            force_fresh: resolved.force_fresh,
            ..SpawnOverrides::default()
        }
    }

    pub(super) fn message_to(
        &self,
        session_id: &str,
        message: String,
        mode: AutoCommandMode,
        freshly_spawned: bool,
    ) -> Result<AgentMessage, Failure> {
        let task_id = self.request.task.id.clone();
        let verifier = self.app.verifiers.resolve(
            &self.request.project_id,
            Some(&self.target_agent),
            &task_id,
        )?;
        Ok(AgentMessage {
            task_id,
            session_id: session_id.to_owned(),
            message,
            mode,
            verifier,
            freshly_spawned,
        })
    }

    /// `reportAutoCommandOutcome`, for the card of the task under this title.
    pub(super) fn reports_to_card(&self, title: &str) -> OnMessageOutcome {
        let (outcomes, title) = (self.app.owed.outcomes.clone(), title.to_owned());
        let request = self.request.clone();
        Rc::new(move |report| {
            let task = MessagedTask {
                project_id: Some(&request.project_id),
                id: &request.task.id,
                title: &title,
            };
            outcomes.report(task, &report)
        })
    }

    /// Runs beside the start, and still logs under its project.
    pub(super) fn detach(&self, work: impl Future<Output = ()> + 'static) {
        crate::detach(&*self.app.background, carry_project_log(work));
    }

    /// `afterRecapTurn`
    fn after_recap_turn(&self, send: Send, dropped: Dropped) -> Result<(), Failure> {
        let Some(gate) = self.recap_turn.borrow().clone() else {
            return send(true, None);
        };
        let controller = AbortController::new();
        let task_id = self.request.task.id.clone();
        let tracked = self.app.passes.track_delivery(&task_id, &controller);
        let waiting = Rc::new(RefCell::new(Some((Waiting { send, dropped }, tracked))));
        let (repos, project_id) = (
            self.app.engines.repos.clone(),
            self.request.project_id.clone(),
        );
        let settle = Rc::new(move |proceeds: bool| {
            let Some((Waiting { send, dropped }, tracked)) = waiting.take() else {
                return;
            };
            drop(tracked);
            let settled = (|| -> Result<(), Failure> {
                if !proceeds {
                    return dropped();
                }
                let task = repos.kept(&project_id)?.tasks().get_by_id(&task_id)?;
                match task.and_then(|task| task.session_id) {
                    Some(session_id) => send(false, Some(session_id)),
                    None => dropped(),
                }
            })();
            if let Err(error) = settled {
                let task = js::first_units(&task_id, 8);
                tracing::error!(
                    "[spawnAgent] Task {task}: a message after its recap was not sent: {error}"
                );
            }
        });
        let called_off = settle.clone();
        let listener = controller.signal().on_abort(move || called_off(false));
        self.detach(async move {
            let proceeds = gate.await;
            drop(listener);
            settle(proceeds);
        });
        Ok(())
    }

    /// `readReturnRecap`
    async fn read_return_recap(
        &self,
        main: &SessionRecord,
        current: &Task,
    ) -> Option<ReturnRecapFacts> {
        let request = &self.request;
        let read = || -> Result<_, Failure> {
            let repos = self.repos()?;
            Ok(repos
                .sessions()
                .list_isolated_since(&request.task.id, main_conversation_left_at(main))?)
        };
        let isolated_runs = match read() {
            Ok(runs) if runs.is_empty() => return None,
            Ok(runs) => runs,
            Err(error) => {
                self.app.report_step(&error, "spawn", "return_recap_read");
                tracing::warn!(
                    "[spawnAgent] Could not read the column sessions task {} ran while its conversation was away: \
                     {error}",
                    request.short_id()
                );
                return None;
            }
        };
        let folder = current
            .worktree_path
            .as_ref()
            .or(request.project_path.as_ref());
        let folder = folder.unwrap_or(&main.cwd).clone();
        let sources = RecapSources {
            commits: self.app.commits.clone(),
            replies: self.app.replies.clone(),
            repos: self.app.engines.repos.clone(),
            project_id: request.project_id.clone(),
        };
        let includes_replies = !request.move_carries_message;
        let gathering = async move {
            gather_return_recap(&folder, &isolated_runs, includes_replies, &sources).await
        };
        let background = self.app.background.clone();
        let services = self.app.services();
        let main_thread = MainThread {
            timers: services.timers.clone(),
            spawn: Rc::new(move |work| background.spawn(work)),
        };
        let reporter = &services.holds.reporter;
        within_budget(
            &main_thread,
            reporter,
            Box::pin(gathering),
            RETURN_RECAP_BUDGET,
            None,
        )
        .await
    }

    /// `droppedAfterRecapReport`
    fn dropped_report(&self, session_id: String, message: String) -> InjectionReport {
        let reason = if self.deferred_opening.borrow().is_none() {
            "The task moved on, or its agent ended, before the recap turn was over, so the message was not sent."
        } else {
            "The task moved on, or its opening prompt did not land, so the message was not sent."
        };
        InjectionReport {
            task_id: self.request.task.id.clone(),
            session_id,
            commands: vec![message.clone()],
            outcome: ReportOutcome::Cancelled,
            unconfirmed_commands: vec![message],
            discarded_draft: None,
            interrupted_turn: false,
            escalated: false,
            reason: Some(reason.to_owned()),
            text_reached_agent: false,
            reached_permission_prompt: false,
        }
    }

    /// `takeMessage`
    fn take_message(&self, message: &str) -> String {
        self.task_command
            .take()
            .unwrap_or_else(|| message.to_owned())
    }

    /// What the agent opens on, once it is known whether its conversation goes on.
    async fn opening_for(
        &self,
        pending: Option<&PendingPrompt>,
        before: &Task,
    ) -> Result<Opening, Failure> {
        let request = &self.request;
        let is_slash = |text: &str| self.app.is_slash_command(text);
        let isolated = resolve_isolated_swimlane_id(Some(&request.to_lane));
        let adapter = self.app.services().agents.get(&self.target_agent);
        let resumed = match adapter {
            Some(adapter) => {
                let repos = self.repos()?;
                repos.sessions().get_latest_for_task_by_type_and_isolation(
                    &request.task.id,
                    adapter.session_type(),
                    isolated,
                )?
            }
            None => None,
        };
        let resumed = resumed.filter(|record| is_resume_eligible(Some(record)));
        let can_resume = resumed.is_some();
        let template = self.gate.resolve().await?;
        request.check_called_off()?;

        let command_before = self.task_command.borrow().clone();
        let message = self.take_message(pending.map_or("", |pending| &pending.message));
        let is_prompt_slot_open = can_resume || template.is_none();
        let may_follow_template = template.is_some()
            && can_follow_template(
                Some(&message),
                pending.map(|pending| &pending.mode),
                template.as_deref(),
                &*self.app.services().is_slash_command,
            );
        let joins_template = may_follow_template && !is_prompt_slot_open;
        let takes_prompt_slot = !message.is_empty() && (is_prompt_slot_open || joins_template);
        if takes_prompt_slot && let Some(pending) = pending {
            *self.taken_from_row.borrow_mut() = Some(pending.message.clone());
        }
        let continuation = request
            .continuation_prompt
            .clone()
            .filter(|_| !takes_prompt_slot && can_resume && !self.is_handoff);
        let lead = if takes_prompt_slot {
            Some(message)
        } else {
            continuation.clone()
        };
        if self.held.claim.borrow().is_none() {
            let claim = self.app.held.claim(&request.project_id, &request.task.id);
            *self.held.claim.borrow_mut() = claim;
        }
        let claim = self.held.claim();
        let facts = match &resumed {
            Some(record)
                if isolated.is_none()
                    && !self.is_handoff
                    && !request.suppress_auto_command
                    && !resolve_force_fresh(Some(&request.to_lane)) =>
            {
                self.read_return_recap(record, before).await
            }
            _ => None,
        };
        let recap = facts.map(|facts| {
            let opening = return_recap_opening_for(lead.as_deref(), claim.is_some(), is_slash);
            (format_return_recap(&facts, opening), opening)
        });
        let defers_lead = matches!(recap, Some((_, ReturnRecapOpening::BeforeCommand)));
        if defers_lead {
            self.taken_from_row.take();
            self.task_command.replace(command_before.clone());
        }
        let opening_lead = match &recap {
            None => lead,
            Some((text, opening)) => {
                tracing::info!(
                    "[spawnAgent] Task {} returns to its main conversation after a column session of its own; its \
                     recap opens the resume ({}).",
                    request.short_id(),
                    match opening {
                        ReturnRecapOpening::Prefix => "prefix",
                        ReturnRecapOpening::BeforeCommand => "before-command",
                        ReturnRecapOpening::Acknowledge => "acknowledge",
                    }
                );
                let lead = lead.filter(|lead| {
                    *opening == ReturnRecapOpening::Prefix && !js::trim(lead).is_empty()
                });
                Some(lead.map_or_else(|| text.clone(), |lead| format!("{text}\n\n{lead}")))
            }
        };
        let carries_held = is_prompt_slot_open || joins_template;
        let message = if !defers_lead && carries_held {
            let held_text = claim.as_ref().map(|claim| claim.text());
            self.app
                .held
                .compose_opening(opening_lead.as_deref(), held_text)
        } else {
            OpeningMessage {
                prompt: opening_lead,
                is_held_after_turn: defers_lead && claim.is_some(),
            }
        };
        Ok(Opening {
            is_held_in_prompt: claim.is_some() && carries_held && !message.is_held_after_turn,
            template,
            message,
            recap,
            continuation,
            command_before,
            takes_prompt_slot,
            is_prompt_slot_open,
            may_follow_template,
        })
    }

    /// `startAgent`
    async fn start_agent(
        self: &Rc<Self>,
        pending: Option<PendingPrompt>,
    ) -> Result<AgentStartReport, Failure> {
        let before = self.task_now()?;
        let before =
            before.filter(|task| task.session_id.as_deref().unwrap_or_default().is_empty());
        let Some(before) = before else {
            return Ok(self.legacy_report.borrow().clone().unwrap_or_default());
        };
        tracing::info!(
            "[spawnAgent] Starting {} for task {}",
            self.target_agent,
            self.request.short_id()
        );
        let opening = self.opening_for(pending.as_ref(), &before).await?;
        let started = self.start_on(&before, opening).await;
        started.inspect_err(|error| {
            if !is_abort(&**error) {
                self.report_failed_start(&before, error);
            }
        })
    }

    fn report_failed_start(&self, task: &Task, error: &Failure) {
        tracing::error!("[spawnAgent] Failed to start session: {error}");
        let agent = &self.target_agent;
        let facts = [("agent", agent.as_str()), ("reason", "resume")];
        let facts = facts.map(|(name, value)| (name.to_owned(), value.into()));
        self.app
            .usage
            .track_event("spawn_failed", Some(UmamiProps::from_iter(facts)));
        self.app.launches.preflight(PreflightFailure {
            cause: "agent_start",
            error: &**error,
            agent: Some(agent),
            start_path: self.request.start_path.unwrap_or(LaunchStartPath::Board),
            already_counted: true,
        });
        self.app.blocked.spawn_blocked(
            task,
            SpawnFailureStep::Agent,
            &**error,
            Some(&self.request.project_id),
            LaunchStartPath::Board,
        );
    }

    async fn start_on(
        self: &Rc<Self>,
        before: &Task,
        opening: Opening,
    ) -> Result<AgentStartReport, Failure> {
        let request = &self.request;
        let prompt = opening.message.prompt.as_deref();
        let opens_on_command = opening.is_prompt_slot_open
            && prompt.is_some_and(|prompt| !prompt.is_empty() && self.app.is_slash_command(prompt));
        let setup_note = request
            .setup_still_running
            .as_deref()
            .filter(|note| !note.is_empty() && !opens_on_command);
        let overrides = SpawnOverrides {
            early_agent: request.early_agent.clone(),
            start_path: request.start_path,
            carried_message_joins_template: opening.may_follow_template && opening.recap.is_none(),
            first_message: opening.template.clone(),
            ..self.overrides_for(before)
        };
        let options = StartOptions {
            permission_override: request.to_lane.permission_mode.as_ref(),
            resume_prompt: prompt,
            agent_override: Some(&self.target_agent),
            handoff_prompt_prefix: setup_note,
            overrides: &overrides,
            signal: &self.stop.token,
        };
        let starts = &self.engine.starts;
        let outcome = starts
            .start(before, opening.template.is_none(), options)
            .await?;
        self.has_started.set(true);
        let has_landed = match outcome.typed_opening {
            Some(typed) => self.type_opening(typed).await?,
            None => true,
        };
        let claim = self.held.claim();
        if outcome.recap_only {
            if let Some(claim) = claim {
                claim.release(false);
            }
            return Ok(withheld());
        }
        let is_unsent = outcome.unsent_prompt.is_some();
        let goes_on = outcome.start_over.is_none();
        if !opening.takes_prompt_slot || is_unsent {
            self.taken_from_row.take();
            self.task_command.replace(opening.command_before.clone());
        }
        let is_deferred = opening.defers_lead() && !opening.takes_prompt_slot && goes_on;
        if opening.continuation.is_some() && (is_unsent || is_deferred) {
            self.continuation.replace(opening.continuation.clone());
        }
        let Some(session_id) = self.session_now()? else {
            return Ok(AgentStartReport::default());
        };
        if goes_on && let Some((text, recap)) = opening.recap {
            self.see_to_recap(&session_id, text, recap, is_unsent)?;
        }
        if let Some(claim) = claim {
            let is_in_prompt = opening.is_held_in_prompt && !is_unsent;
            if opening.message.is_held_after_turn {
                self.goes_after_lead_turn.set(true);
            } else if is_in_prompt {
                self.held.is_handed_off.set(true);
                self.settle_opened_claim(claim, session_id, has_landed);
            } else {
                self.joins_next_message.set(true);
            }
        }
        Ok(AgentStartReport::default())
    }

    /// The held messages were in the opening, so what became of it is what became of them.
    fn settle_opened_claim(&self, claim: Rc<HeldClaim>, session_id: String, has_landed: bool) {
        let deferred = self.deferred_opening.borrow().clone();
        if !has_landed {
            claim.release(true);
        } else if let Some(landing) = deferred {
            self.detach(async move {
                if landing.await {
                    claim.commit(&session_id);
                } else {
                    claim.release(true);
                }
            });
        } else {
            self.app.held.commit_when_session_runs(&claim, &session_id);
        }
    }

    fn see_to_recap(
        &self,
        session_id: &str,
        text: String,
        opening: ReturnRecapOpening,
        is_unsent: bool,
    ) -> Result<(), Failure> {
        let recaps = &self.app.recaps;
        match opening {
            ReturnRecapOpening::BeforeCommand => {
                recaps.mark(session_id, RecapKind::Return);
                let turn = recaps.ended(session_id, RETURN_RECAP_TURN_WAIT.as_secs_f64() * 1000.0);
                self.recap_turn.replace(Some(turn.shared()));
            }
            ReturnRecapOpening::Acknowledge => recaps.mark(session_id, RecapKind::Return),
            ReturnRecapOpening::Prefix => {
                if is_unsent {
                    self.recap.replace(Some(text));
                }
                return Ok(());
            }
        }
        if is_unsent {
            let message = self.message_to(session_id, text, AutoCommandMode::Immediate, true)?;
            let (recaps, session_id) = (recaps.clone(), session_id.to_owned());
            let on_outcome = move |report: InjectionReport| {
                if !was_delivered(&report) {
                    recaps.forget(&session_id, true);
                }
                Ok(())
            };
            self.app.messages.send(message, Rc::new(on_outcome));
        }
        Ok(())
    }

    /// `deliverToAgent`. It answers what the row's run says instead of "Sent".
    fn deliver(
        &self,
        message: &str,
        mode: AutoCommandMode,
        run_id: Option<String>,
    ) -> Result<Option<String>, Failure> {
        let queued_text = || Some(QUEUED_WITH_THE_AGENT.to_owned());
        if self.request.suppress_auto_command {
            return Ok(None);
        }
        if self
            .taken_from_row
            .borrow_mut()
            .take_if(|taken| taken == message)
            .is_some()
        {
            let is_queued = self.session_now()?.is_some_and(|session_id| {
                self.status_of(&session_id) == Some(SessionStatus::Queued)
            });
            return Ok(queued_text().filter(|_| is_queued));
        }
        let effective = self.take_message(message);
        let Some(task) = self.task_now()?.filter(|_| !effective.is_empty()) else {
            return Ok(None);
        };
        let Some(session_id) = task.session_id.filter(|session_id| !session_id.is_empty()) else {
            return Ok(None);
        };
        let (mut outgoing, mut owed) = (effective.clone(), effective);
        let mut carried = None;
        let claim = self.held.claim().filter(|claim| !claim.is_settled());
        if self.joins_next_message.get()
            && let Some(claim) = claim
        {
            self.joins_next_message.set(false);
            let opening = self
                .app
                .held
                .compose_opening(Some(&outgoing), Some(claim.text()));
            if opening.is_held_after_turn {
                self.goes_after_lead_turn.set(true);
            } else {
                outgoing = opening.prompt.unwrap_or(outgoing);
                self.held.is_handed_off.set(true);
                carried = Some(claim);
            }
        }
        if !self.app.is_slash_command(&outgoing)
            && let Some(recap) = self.recap.take()
        {
            outgoing = format!("{recap}\n\n{outgoing}");
            owed = format!("{recap}\n\n{owed}");
        }
        let (app, project_id) = (&self.app, &self.request.project_id);
        let owed = OwedMessage {
            message: owed,
            mode,
            run_id: run_id.clone(),
        };
        let is_queued =
            app.owed
                .owe_while_queued(project_id, &session_id, &task.swimlane_id, &[owed])?;
        let to_card = self.reports_to_card(&task.title);
        let mut report = app.owed.revising_sent_run(project_id, run_id, to_card);
        if is_queued {
            report = app.owed.unless_still_owed(project_id, &task.id, report);
        }
        self.send_after_recap(session_id, outgoing, mode, carried, Some(report))?;
        Ok(queued_text().filter(|_| is_queued))
    }

    /// Sends a message now, or once the recap's turn is over.
    fn send_after_recap(
        &self,
        session_id: String,
        message: String,
        mode: AutoCommandMode,
        carried: Option<Rc<HeldClaim>>,
        report: Option<OnMessageOutcome>,
    ) -> Result<(), Failure> {
        let dropped: Dropped = {
            let lost = self.dropped_report(session_id.clone(), message.clone());
            let (carried, report) = (carried.clone(), report.clone());
            Box::new(move || {
                if let Some(report) = report {
                    report(lost)?;
                }
                if let Some(carried) = carried {
                    carried.release(true);
                }
                Ok(())
            })
        };
        let (verifiers, messages) = (self.app.verifiers.clone(), self.app.messages.clone());
        let (request, agent) = (self.request.clone(), self.target_agent.clone());
        let send = Box::new(move |freshly_spawned, session_now: Option<String>| {
            let task_id = request.task.id.clone();
            let outgoing = AgentMessage {
                session_id: session_now.unwrap_or(session_id),
                message,
                mode,
                verifier: verifiers.resolve(&request.project_id, Some(&agent), &task_id)?,
                freshly_spawned,
                task_id,
            };
            let on_outcome = move |sent: InjectionReport| {
                if let Some(report) = &report {
                    report(sent.clone())?;
                }
                if let Some(carried) = &carried {
                    carried.settle_from_report(&sent_report(&sent), true);
                }
                Ok(())
            };
            messages.send(outgoing, Rc::new(on_outcome));
            Ok(())
        });
        self.after_recap_turn(send, dropped)
    }

    /// `deliverHeldRemainder`: what the rows of the column took nowhere.
    fn deliver_remainder(&self) -> Result<(), Failure> {
        if self.request.signal.is_aborted() {
            return Ok(());
        }
        let Some(session_id) = self.session_now()? else {
            return Ok(());
        };
        let held = self
            .held
            .claim()
            .filter(|claim| !claim.is_settled() && !self.held.is_handed_off.get());
        if self.goes_after_lead_turn.get()
            && let Some(claim) = &held
        {
            let (messages, claimed, session_id) =
                (self.app.held.clone(), claim.clone(), session_id.clone());
            let lost = claim.clone();
            self.after_recap_turn(
                Box::new(move |_, session_now| {
                    messages.paste_after_turn(&claimed, &session_now.unwrap_or(session_id));
                    Ok(())
                }),
                Box::new(move || {
                    lost.release(true);
                    Ok(())
                }),
            )?;
            self.held.is_handed_off.set(true);
        }
        let carried = held.filter(|_| self.joins_next_message.get());
        let parts = [
            self.recap.take(),
            self.continuation.take(),
            carried.as_ref().map(|claim| claim.text().to_owned()),
        ];
        let parts = parts.into_iter().flatten();
        let parts: Vec<String> = parts.filter(|part| !js::trim(part).is_empty()).collect();
        if parts.is_empty() {
            return Ok(());
        }
        if carried.is_some() {
            self.joins_next_message.set(false);
            self.held.is_handed_off.set(true);
        }
        self.send_after_recap(
            session_id,
            parts.join("\n\n"),
            AutoCommandMode::Immediate,
            carried,
            None,
        )
    }

    /// `legacySpawnAgent`: a row of an older version that starts an agent of its own.
    async fn start_legacy(self: &Rc<Self>, config: AutomationConfig) -> Result<(), Failure> {
        let request = &self.request;
        let outcome = self
            .engine
            .starts
            .start_for_automation(
                &config,
                &request.task,
                request.to_lane.permission_mode.as_ref(),
                Some(&self.target_agent),
                &self.overrides_for(&request.task),
                &self.stop.token,
            )
            .await?;
        self.has_started.set(true);
        if let Some(typed) = outcome.typed_opening {
            self.type_opening(typed).await?;
        }
        if outcome.recap_only {
            self.legacy_report.replace(Some(withheld()));
        }
        Ok(())
    }

    /// The rows of the column, which start the agent when the first of them needs it.
    async fn run_rows(self: &Rc<Self>) -> Result<(), Failure> {
        let request = &self.request;
        let starts = self.clone();
        let start_agent: StartAgent = Rc::new(move |pending| {
            let run = starts.clone();
            Box::pin(async move { run.start_agent(pending).await })
        });
        let delivers = self.clone();
        let deliver: Call<MessageDelivery, Option<String>> = Rc::new(move |delivery| {
            let mode = delivery.mode.known().unwrap_or(AutoCommandMode::Immediate);
            let delivered = delivers.deliver(&delivery.message, mode, Some(delivery.run_id));
            Box::pin(async { delivered })
        });
        let legacy = self.clone();
        let start_legacy: Call<AutomationConfig, ()> = Rc::new(move |config| {
            let run = legacy.clone();
            Box::pin(async move { run.start_legacy(config).await })
        });
        let rest = RowOptions {
            start_agent: Some(start_agent),
            suppress_agent_messages: request.suppress_auto_command,
            legacy_spawn_agent: Some(start_legacy),
            on_progress: Some(self.app.progress.callback(&request.task.id)),
            join_condition: self.gate.join_condition.clone(),
            ..RowOptions::new(request.signal.clone(), deliver, self.app.notifier())
        };
        let from = self.app.column_it_left(request);
        let options = GroupOptions {
            only_rows_needing_agent: request.resumes_entry,
            columns: GroupColumns {
                from: from.as_ref(),
                to: Some(&request.to_lane),
            },
            ..GroupOptions::new(rest)
        };
        let summary = self
            .engine
            .automations
            .run(
                &request.task,
                &request.to_lane,
                AutomationTrigger::Enter,
                options,
            )
            .await?;
        self.app.report_failed_rows(request, &summary);
        Ok(())
    }

    /// A start with no other agent's work to hand over.
    pub(super) async fn enter(self: &Rc<Self>) -> Result<(), Failure> {
        let request = &self.request;
        let command = js::trim(request.task.auto_command.as_deref().unwrap_or_default());
        if !request.suppress_auto_command && !command.is_empty() {
            let variables = self
                .app
                .variables
                .for_task(&request.project_id, &request.task)?;
            self.task_command
                .replace(Some(interpolate_task_template(command, &variables)));
        }
        if let Err(error) = self.run_rows().await {
            if is_abort(&*error) {
                return Err(error);
            }
            tracing::error!("[spawnAgent] Automations failed: {error}");
        }
        let Some(after) = self.task_now()? else {
            return Ok(());
        };
        let has_command = || self.task_command.borrow().is_some();
        if after
            .session_id
            .is_some_and(|session_id| !session_id.is_empty())
        {
            if self.has_started.get() && has_command() && !request.signal.is_aborted() {
                if self.legacy_report.borrow().is_some() {
                    tracing::info!(
                        "[spawnAgent] Task {}: the conversation had expired and the agent is waiting on its recap, \
                         so the task's command is not sent.",
                        request.short_id()
                    );
                } else {
                    self.deliver("", AutoCommandMode::Immediate, None)?;
                }
            }
            return self.deliver_remainder();
        }
        let started = async {
            let nothing = PendingPrompt {
                message: String::new(),
                mode: OrUnknown::Known(AutoCommandMode::Immediate),
            };
            self.start_agent(Some(nothing)).await?;
            if has_command() {
                self.deliver("", AutoCommandMode::Immediate, None)?;
            }
            self.deliver_remainder()
        };
        // What stopped the start has been reported.
        started.await.or_else(|error| {
            if is_abort(&*error) {
                Err(error)
            } else {
                Ok(())
            }
        })
    }
}

fn withheld() -> AgentStartReport {
    AgentStartReport {
        withhold_messages: Some(EXPIRED_CONVERSATION_SKIP_REASON.to_owned()),
    }
}
