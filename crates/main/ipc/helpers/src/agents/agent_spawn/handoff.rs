//! A start after another agent worked on the task: the new agent is told where the old conversation is.

use std::rc::Rc;

use kangentic_agent_codex::handoff::{
    SessionHistoryReferenceOptions, build_session_history_reference,
};
use kangentic_agent_common::agent::cli::cli_target::place_of_record;
use kangentic_agent_launch::prompt::{interpolate_task_template, interpolate_template};
use kangentic_automations::app::InjectionOutcome;
use kangentic_automations::held_messages::HeldClaim;
use kangentic_automations::runner::row_guards;
use kangentic_automations::turn_end::{BackgroundPaste, PasteSource};
use kangentic_db_repositories::{HandoffInput, HandoffRepository, OwedMessage};
use kangentic_shared_content::automations::manifest::can_task_run_automations;
use kangentic_shared_domain::js;
use kangentic_shared_types::{AutoCommandMode, ColumnAutomation, OrUnknown, SessionRecord, Task};
use kangentic_transition_engine::messages::terminal_submit_scheduler::InjectionReport;
use kangentic_transition_engine::resume::resume_prompt_delivery::text_left_to_type;
use kangentic_transition_engine::spawn::column_strategy::{
    RowGuards, resolve_column_message, resolve_effective_auto_command,
};
use kangentic_transition_engine::spawn::spawn_progress::SpawnPhase;
use kangentic_transition_engine::transition_engine::{SpawnOverrides, StartOptions};

use super::lane::can_follow_template;
use super::run::SpawnRun;
use crate::agents::spawn_failure::is_abort;
use crate::app::Failure;
use crate::messages::owed_message_delivery::{OnMessageOutcome, sent_report};

/// `row-guards.ts`
struct Guards;

impl RowGuards for Guards {
    fn has_guard(&self, row: &ColumnAutomation) -> bool {
        row_guards::has_guard(row)
    }

    fn has_guard_besides_task_lines(&self, row: &ColumnAutomation) -> bool {
        row_guards::has_guard_besides_task_lines(row)
    }

    fn row_matches_task_filter(&self, row: &ColumnAutomation, task: &Task) -> bool {
        row_guards::row_matches_task_filter(row, task)
    }
}

/// What the new agent is told, and the row that keeps it.
#[derive(Default)]
struct Prepared {
    pointer: Option<String>,
    handoff_id: Option<String>,
}

/// What the column or the task has to say to the new agent.
struct ColumnText {
    text: Option<String>,
    mode: OrUnknown<AutoCommandMode>,
}

/// What still has to reach the new agent once it runs.
struct Leftover {
    task: Task,
    session_id: String,
    /// The column's text, unless the agent waits on its recap.
    text: Option<String>,
    mode: AutoCommandMode,
    /// The start had the column's text in its opening.
    is_in_opening: bool,
    /// What the start could not put on the command line.
    unsent: Option<String>,
    held: Option<Rc<HeldClaim>>,
}

fn warn_of_pointer(task_id: &str, outcome: InjectionOutcome) {
    let said = match outcome {
        InjectionOutcome::Confirmed | InjectionOutcome::Unconfirmed => return,
        InjectionOutcome::Failed => "failed",
        InjectionOutcome::Aborted | InjectionOutcome::Cancelled => "cancelled",
    };
    let task = js::first_units(task_id, 8);
    tracing::warn!(
        "[spawnAgent] Handoff for task {task}: the history pointer was not pasted ({said})."
    );
}

impl SpawnRun {
    pub(super) async fn hand_off(self: &Rc<Self>) -> Result<(), Failure> {
        let (request, progress) = (&self.request, &self.app.progress);
        let task_id = &request.task.id;
        let source = request.task.agent.clone().unwrap_or_default();
        tracing::info!(
            "[spawnAgent] Handoff: {source} -> {} for task {}",
            self.target_agent,
            request.short_id()
        );
        progress.emit(task_id, SpawnPhase::PackagingHandoff);
        request.check_called_off()?;
        let prepared = match self.prepare_handoff(source).await {
            Ok(prepared) => prepared,
            Err(error) if is_abort(&*error) => return Err(error),
            Err(error) => {
                self.app.report_step(&error, "handoff", "handoff_prepare");
                tracing::error!(
                    "[spawnAgent] Handoff preparation failed (continuing without context): {error}"
                );
                Prepared::default()
            }
        };
        progress.emit(task_id, SpawnPhase::DetectingAgent);
        let claim = self.app.held.claim(&request.project_id, task_id);
        self.held.claim.replace(claim.clone());

        let before = self.task_now()?.unwrap_or_else(|| request.task.clone());
        let column = self.column_text(&before)?;
        let template = self.gate.resolve().await?;
        request.check_called_off()?;
        let is_joined = can_follow_template(
            column.text.as_deref(),
            Some(&column.mode),
            template.as_deref(),
            &*self.app.services().is_slash_command,
        );
        let held_text = claim.as_ref().map(|claim| claim.text());
        let opening = is_joined
            .then(|| {
                self.app
                    .held
                    .compose_opening(column.text.as_deref(), held_text)
            })
            .filter(|opening| !opening.is_held_after_turn)
            .and_then(|opening| opening.prompt);

        let overrides = SpawnOverrides {
            carried_message_joins_template: opening.is_some(),
            first_message: template.clone(),
            ..self.overrides_for(&request.task)
        };
        let options = StartOptions {
            permission_override: request.to_lane.permission_mode.as_ref(),
            resume_prompt: opening.as_deref(),
            agent_override: Some(&self.target_agent),
            handoff_prompt_prefix: prepared.pointer.as_deref(),
            overrides: &overrides,
            signal: &self.stop.token,
        };
        let starts = &self.engine.starts;
        let outcome = match starts
            .start(&request.task, template.is_none(), options)
            .await
        {
            Ok(outcome) => outcome,
            Err(error) => {
                let error = Failure::from(error);
                if is_abort(&*error) {
                    return Err(error);
                }
                self.app.report_step(&error, "handoff", "handoff_start");
                tracing::error!("[spawnAgent] Failed to start handoff session: {error}");
                return Ok(());
            }
        };
        let unsent = text_left_to_type(
            outcome.typed_opening.as_deref(),
            outcome.unsent_prompt.as_deref(),
        );
        if let Some(task) = self.task_now()?
            && let Some(session_id) = task.session_id.clone().filter(|id| !id.is_empty())
        {
            self.finish_handoff(prepared.handoff_id.as_deref(), task_id);
            if outcome.recap_only && column.text.is_some() {
                tracing::info!(
                    "[spawnAgent] Handoff for task {}: the conversation had expired and the agent is waiting on its \
                     recap, so the column's message is not sent.",
                    request.short_id()
                );
            }
            self.deliver_leftover(Leftover {
                task,
                session_id,
                text: column.text.filter(|_| !outcome.recap_only),
                mode: column.mode.known().unwrap_or(AutoCommandMode::Immediate),
                is_in_opening: opening.is_some() && !outcome.recap_only,
                unsent,
                held: claim.clone().filter(|_| !outcome.recap_only),
            })?;
        }
        if outcome.recap_only
            && let Some(claim) = claim
        {
            claim.release(false);
        }
        Ok(())
    }

    async fn prepare_handoff(&self, source: String) -> Result<Prepared, Failure> {
        let latest = {
            let repos = self.repos()?;
            repos
                .sessions()
                .get_latest_for_task(&self.request.task.id)?
        };
        let history = match &latest {
            Some(record) => self.locate_history(&source, record).await?,
            None => None,
        };
        let agents = &self.app.services().agents;
        let target = agents.get(&self.target_agent);
        let pointer = build_session_history_reference(SessionHistoryReferenceOptions {
            source_agent: source.clone(),
            session_file_path: history.clone(),
            target_has_mcp_access: target.is_some_and(|agent| agent.has_tools_on_first_turn()),
        });
        let handoff_id = self
            .record_handoff(source, latest.map(|record| record.id), history)
            .inspect_err(|error| {
                self.app.report_step(error, "handoff", "handoff_record");
                tracing::error!("[spawnAgent] Failed to store handoff record: {error}");
            });
        Ok(Prepared {
            pointer: Some(pointer),
            handoff_id: handoff_id.ok(),
        })
    }

    async fn locate_history(
        &self,
        source: &str,
        record: &SessionRecord,
    ) -> Result<Option<String>, Failure> {
        let conversation = record
            .agent_session_id
            .as_deref()
            .filter(|id| !id.is_empty());
        let adapter = self.app.services().agents.get(source);
        let (Some(conversation), Some(adapter)) = (conversation, adapter) else {
            return Ok(None);
        };
        let place = place_of_record(record.cli_target.as_deref());
        let transcript = record.transcript_path.as_deref();
        let located = adapter.locate_session_history_file(
            conversation,
            &record.cwd,
            place.as_ref(),
            transcript,
        );
        Ok(located.await?)
    }

    fn record_handoff(
        &self,
        from_agent: String,
        from_session_id: Option<String>,
        session_history_path: Option<String>,
    ) -> Result<String, Failure> {
        let repos = self.repos()?;
        let handoffs = HandoffRepository::new(repos.database(), &*self.app.engines.repos.stamps);
        let record = handoffs.insert(HandoffInput {
            task_id: self.request.task.id.clone(),
            from_session_id,
            to_session_id: None,
            from_agent,
            to_agent: self.target_agent.clone(),
            trigger: "column_transition".to_owned(),
            session_history_path,
        })?;
        Ok(record.id)
    }

    /// Notes the session that the handoff went to.
    fn finish_handoff(&self, handoff_id: Option<&str>, task_id: &str) {
        let Some(handoff_id) = handoff_id else {
            return;
        };
        let finish = || -> Result<(), Failure> {
            let repos = self.repos()?;
            if let Some(target) = repos.sessions().get_latest_for_task(task_id)? {
                HandoffRepository::new(repos.database(), &*self.app.engines.repos.stamps)
                    .update_to_session(handoff_id, &target.id)?;
            }
            Ok(())
        };
        if let Err(error) = finish() {
            self.app.report_step(&error, "handoff", "handoff_finalize");
            tracing::error!("[spawnAgent] Failed to finalize handoff: {error}");
        }
    }

    fn column_text(&self, task: &Task) -> Result<ColumnText, Failure> {
        let request = &self.request;
        let message = if can_task_run_automations(task.automations_disabled).is_ok() {
            let repos = self.app.repos_of(&request.project_id)?;
            let rows = repos.automations().list_for_column(&request.to_lane.id)?;
            resolve_column_message(&rows, Some(task), &Guards)
        } else {
            None
        };
        if message.as_ref().is_some_and(|message| message.guarded) {
            tracing::info!(
                "[spawnAgent] Handoff for task {}: the column's message has a Condition or Frequency limit, so it is \
                 not sent.",
                request.short_id()
            );
        }
        let message = message.filter(|message| !message.guarded);
        let own = task.auto_command.as_deref();
        let is_own = !js::trim(own.unwrap_or_default()).is_empty();
        let column_text = message.as_ref().map(|message| message.message.as_str());
        let text = resolve_effective_auto_command(own, column_text)
            .filter(|text| !request.suppress_auto_command && !js::trim(text).is_empty());
        let text = match text {
            Some(text) => {
                let variables = self.app.variables.for_task(&request.project_id, task)?;
                Some(if is_own {
                    interpolate_task_template(text, &variables)
                } else {
                    interpolate_template(text, &variables)
                })
            }
            None => None,
        };
        Ok(ColumnText {
            text,
            mode: message.map_or(OrUnknown::Known(AutoCommandMode::Immediate), |message| {
                message.mode
            }),
        })
    }

    fn deliver_leftover(&self, left: Leftover) -> Result<(), Failure> {
        let (typed, is_pointer_after_turn, is_held_after_turn);
        if left.is_in_opening {
            (is_pointer_after_turn, is_held_after_turn) = (false, false);
            typed = left.unsent.clone();
            if typed.is_none()
                && let Some(claim) = &left.held
            {
                self.app
                    .held
                    .commit_when_session_runs(claim, &left.session_id);
                self.held.is_handed_off.set(true);
            }
        } else {
            let held_text = left.held.as_ref().map(|claim| claim.text());
            let opening = self
                .app
                .held
                .compose_opening(left.text.as_deref(), held_text);
            is_held_after_turn = opening.is_held_after_turn;
            let is_command = |text: &String| self.app.is_slash_command(text);
            is_pointer_after_turn =
                left.unsent.is_some() && opening.prompt.as_ref().is_some_and(is_command);
            typed = match (
                left.unsent.clone().filter(|_| !is_pointer_after_turn),
                opening.prompt,
            ) {
                (Some(pointer), Some(message)) => Some(format!("{pointer}\n\n{message}")),
                (pointer, message) => pointer.or(message),
            };
        }
        if let Some(typed) = typed {
            let carried = left
                .held
                .clone()
                .filter(|_| !is_held_after_turn && !self.held.is_handed_off.get());
            self.send_leftover(&left, typed, carried)?;
        }
        let pointer = left.unsent.filter(|_| is_pointer_after_turn);
        let held = left.held.filter(|_| is_held_after_turn);
        self.paste_after_lead(&left.session_id, pointer, held);
        Ok(())
    }

    fn send_leftover(
        &self,
        left: &Leftover,
        typed: String,
        carried: Option<Rc<HeldClaim>>,
    ) -> Result<(), Failure> {
        let (app, project_id) = (&self.app, &self.request.project_id);
        let task = &left.task;
        let is_queued = match &left.text {
            Some(text) if !left.is_in_opening => {
                let owed = OwedMessage {
                    message: text.clone(),
                    mode: left.mode,
                    run_id: None,
                };
                app.owed.owe_while_queued(
                    project_id,
                    &left.session_id,
                    &task.swimlane_id,
                    &[owed],
                )?
            }
            _ => false,
        };
        let mut on_outcome = left.text.clone().map_or_else(
            || Rc::new(|_| Ok(())) as _,
            |text| self.on_column_text(task, text),
        );
        if is_queued {
            on_outcome = app.owed.unless_still_owed(project_id, &task.id, on_outcome);
        }
        let message = self.message_to(&left.session_id, typed, left.mode, true)?;
        if carried.is_some() {
            self.held.is_handed_off.set(true);
        }
        let heard = move |report: InjectionReport| {
            on_outcome(report.clone())?;
            if let Some(carried) = &carried {
                carried.settle_from_report(&sent_report(&report), true);
            }
            Ok(())
        };
        app.messages.send(message, Rc::new(heard));
        Ok(())
    }

    /// `reportColumnText`: a text that did not arrive is held for the task's next agent.
    fn on_column_text(&self, task: &Task, text: String) -> OnMessageOutcome {
        let to_card = self.reports_to_card(&task.title);
        let (repos, held) = (self.app.engines.repos.clone(), self.app.held.clone());
        let (project_id, task) = (self.request.project_id.clone(), task.clone());
        Rc::new(move |report| {
            to_card(report.clone())?;
            let now = repos.kept(&project_id)?.tasks().get_by_id(&task.id)?;
            let has_stayed = now.is_some_and(|now| now.swimlane_id == task.swimlane_id);
            let sent = sent_report(&report);
            held.hold_undelivered_opening(Some(&project_id), &task.id, &text, &sent, has_stayed)
        })
    }

    /// Pastes what a command could not carry, once the command's turn is over.
    fn paste_after_lead(
        &self,
        session_id: &str,
        pointer: Option<String>,
        held: Option<Rc<HeldClaim>>,
    ) {
        let parts = [
            pointer.clone(),
            held.as_ref().map(|claim| claim.text().to_owned()),
        ];
        let parts: Vec<String> = parts.into_iter().flatten().collect();
        if parts.is_empty() {
            return;
        }
        if held.is_some() {
            self.held.is_handed_off.set(true);
        }
        let source = if held.is_some() && pointer.is_none() {
            PasteSource::HeldMessage
        } else {
            PasteSource::Automation
        };
        let task_id = self.request.task.id.clone();
        self.app.typing.paste_in_background(BackgroundPaste {
            task_id: task_id.clone(),
            session_id: session_id.to_owned(),
            message: parts.join("\n\n"),
            on_outcome: Box::new(move |report| match held {
                Some(claim) => claim.settle_from_report(report, true),
                None => warn_of_pointer(&task_id, report.outcome),
            }),
            accept_held: false,
            into_running_turn: false,
            source,
            on_entered: None,
        });
    }
}

#[cfg(test)]
mod tests {
    use kangentic_shared_types::ColumnAutomation;
    use kangentic_transition_engine::spawn::column_strategy::RowGuards;
    use serde_json::json;

    use super::{Guards, InjectionOutcome, warn_of_pointer};
    use kangentic_port_fixtures::Log;

    /// The new agent goes on without the old conversation when the paste of its place fails, and only the log says so.
    #[test]
    fn a_pointer_to_the_history_that_was_not_pasted_is_logged() {
        for (outcome, said) in [
            (InjectionOutcome::Failed, "not pasted (failed)."),
            (InjectionOutcome::Aborted, "not pasted (cancelled)."),
            (InjectionOutcome::Cancelled, "not pasted (cancelled)."),
        ] {
            let log = Log::listen();
            warn_of_pointer("task-1234567890", outcome);
            log.assert_says(&["WARN", "Handoff for task task-123", said], &[]);
        }
    }

    /// `row-guards.ts`: a row for some priorities is guarded, but by nothing besides its task lines.
    #[test]
    fn a_row_with_only_task_lines_is_guarded_by_them_alone() {
        let row: ColumnAutomation = serde_json::from_value(json!({
            "id": "a", "swimlane_id": "s", "name": "Tell", "type": "send_message", "trigger": "enter",
            "position": 0, "enabled": true, "config": {}, "condition": null, "final_line": null,
            "text_match_source": "agent", "max_runs": null, "created_at": "t", "updated_at": "t",
            "filter": { "priorities": { "with": [3], "without": [] }, "labels": { "with": [], "without": [] } },
        }))
        .unwrap();
        assert!(Guards.has_guard(&row));
        assert!(!Guards.has_guard_besides_task_lines(&row));
    }
}
