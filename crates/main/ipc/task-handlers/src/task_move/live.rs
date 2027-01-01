//! A move into a column where the agent that runs goes on, or makes room for another one.

use std::rc::Rc;

use kangentic_agent_launch::prompt::{TemplateMove, interpolate_task_template};
use kangentic_automations::runner::row_guards;
use kangentic_automations::turn_end::{BackgroundPaste, PasteSource};
use kangentic_ipc_task_lifecycle::agents::live_session_fate::LiveSessionFate;
use kangentic_ipc_task_lifecycle::messages::exit_message_carry::CarriedTo;
use kangentic_ipc_task_lifecycle::messages::owed_message_delivery::{
    OnMessageOutcome, report_of_paste,
};
use kangentic_shared_content::automations::manifest::can_task_run_automations;
use kangentic_shared_domain::js;
use kangentic_shared_domain::templates::{TaskTemplateVarName, template_uses_var};
use kangentic_shared_types::{
    AutoCommandMode, AutomationTrigger, ColumnAutomation, Project, Task, TaskUpdateInput,
};
use kangentic_transition_engine::agent::Agent;
use kangentic_transition_engine::messages::injection_plan::{
    InjectionPlan, InjectionPlanInput, InjectionRestartReason, prepare_injection_plan,
    resolve_reported_effort, restart_phase_for,
};
use kangentic_transition_engine::messages::terminal_submit_scheduler::ScheduleKeystrokesOptions;
use kangentic_transition_engine::sessions::session_isolation::{
    resolve_force_fresh, resolve_isolated_swimlane_id,
};
use kangentic_transition_engine::spawn::column_strategy::{
    ColumnMessage, RowGuards, resolve_column_message, resolve_effective_auto_command,
};
use kangentic_transition_engine::spawn::spawn_progress::SpawnPhase;

use super::columns::{Carried, EnterGroup, mode_of, opened};
use super::commit::{Live, Moved};
use super::{Move, Planned, filled, short};
use crate::app::{Failure, KeptRepos, defaults_of};

/// `row-guards.ts`, as the column's message is read.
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

/// What the agent is told as its task comes to the column.
struct Message {
    text: String,
    /// There is a message, even when nothing is left of it once its variables are filled in.
    has_template: bool,
    mode: AutoCommandMode,
    /// The row it comes from, when it is the column's.
    row_id: Option<String>,
}

impl Move {
    /// `suspendLiveSessionForRespawn`. Gives the column whose isolated session it was, if it was one.
    async fn suspend_for_restart(
        &self,
        moved: &Moved,
        session_id: &str,
        phase: SpawnPhase,
        changes: TaskUpdateInput,
    ) -> Result<Option<String>, Failure> {
        let active = self.parts.with_sessions(&moved.project.id, |sessions| {
            sessions.get_latest_for_task(&moved.task.id)
        })?;
        let isolated_in = active
            .as_ref()
            .and_then(|record| record.isolated_swimlane_id.clone());
        // The record may have changed while the turn went on.
        let record = if self.wait_if_own_session(moved, session_id).await {
            self.own_record(moved, Some(session_id))?
        } else {
            active
        };
        self.parts.progress.emit(&moved.task.id, phase);
        let ended = async {
            self.settle_record(moved, session_id, record.as_ref(), true)?;
            self.end_session(moved, session_id, changes).await
        }
        .await;
        if ended.is_err() {
            self.parts.progress.clear(&moved.task.id);
        }
        ended.map(|()| isolated_in)
    }

    /// Does to the session that runs what the column asks for. `None` when the agent that follows is planned as if
    /// none had run.
    pub(super) async fn change_live(
        &self,
        moved: &Moved,
        live: Live,
        carried: Carried,
    ) -> Result<Option<Planned>, Failure> {
        let task = &moved.task;
        let short_id = short(&task.id);
        let session_id = live.session_id.as_str();
        self.parts.keystrokes.cancel(&task.id);
        match &live.fate {
            LiveSessionFate::Switch => {
                let changes = TaskUpdateInput::no_change(&task.id);
                let isolated_in = self
                    .suspend_for_restart(moved, session_id, SpawnPhase::NewSession, changes)
                    .await?;
                let active = isolated_in.as_deref().unwrap_or("main");
                let target = resolve_isolated_swimlane_id(Some(&moved.to_lane)).unwrap_or("main");
                let is_fresh = resolve_force_fresh(Some(&moved.to_lane));
                let how = if is_fresh {
                    "force-fresh"
                } else {
                    "resume-or-spawn"
                };
                tracing::info!(
                    "[TASK_MOVE] Session switch for task {short_id}: {active} -> {target} ({how}; suspended live \
                     session; Phase 3 will spawn/resume the target)."
                );
                Ok(Some(Planned::Start(Box::new(
                    moved.start(task.clone(), None),
                ))))
            }
            LiveSessionFate::Handoff { target_agent } => {
                let is_locked = filled(task.agent_override.as_deref()).is_some();
                let changes = TaskUpdateInput {
                    model_override: (!is_locked).then_some(None),
                    effort_override: (!is_locked).then_some(None),
                    ..TaskUpdateInput::no_change(&task.id)
                };
                self.suspend_for_restart(moved, session_id, SpawnPhase::SwitchingAgent, changes)
                    .await?;
                let overrides = if is_locked {
                    "Kept model/effort overrides (task has locked agent_override)."
                } else {
                    "Cleared model/effort overrides."
                };
                let agent = task.agent.as_deref().unwrap_or("null");
                tracing::info!(
                    "[TASK_MOVE] Suspending session for task {short_id} (agent change: {agent} -> {target_agent}). \
                     {overrides} Will handoff to new agent."
                );
                Ok(None)
            }
            LiveSessionFate::Restart(reason) => {
                let phase = restart_phase_for(*reason);
                let why = match reason {
                    InjectionRestartReason::Model => "model",
                    InjectionRestartReason::Effort => "effort",
                    InjectionRestartReason::PlanMode => "plan-mode",
                };
                let start = self.restart(moved, session_id, phase, &carried).await?;
                tracing::info!(
                    "[TASK_MOVE] Suspending session for task {short_id} ({why} change requires respawn). Will respawn \
                     with destination column flags."
                );
                Ok(Some(start))
            }
            LiveSessionFate::Yield => {
                let phase = SpawnPhase::QueuingForColumn;
                let start = self.restart(moved, session_id, phase, &carried).await?;
                tracing::info!(
                    "[TASK_MOVE] Suspending session for task {short_id} (its column is full). Will resume in the same \
                     conversation on its turn."
                );
                Ok(Some(start))
            }
            LiveSessionFate::Keep => {
                let project = live.project.as_ref();
                self.keep(moved, session_id, project).await.map(Some)
            }
        }
    }

    /// Ends the agent so that it comes back in the same conversation. Its old column's messages wait for it.
    async fn restart(
        &self,
        moved: &Moved,
        session_id: &str,
        phase: SpawnPhase,
        carried: &Carried,
    ) -> Result<Planned, Failure> {
        let task = &moved.task;
        let suspended = self
            .suspend_for_restart(
                moved,
                session_id,
                phase,
                TaskUpdateInput::no_change(&task.id),
            )
            .await;
        let to = CarriedTo {
            project_id: &moved.project.id,
            task_id: &task.id,
            column_name: &moved.to_lane.name,
            restart_failed: suspended.is_err(),
        };
        self.parts.carried.hold(&mut carried.borrow_mut(), to);
        suspended?;
        let continuation_prompt = self.asked.continuation_prompt.clone();
        let start = moved.start(task.clone(), continuation_prompt);
        Ok(Planned::Start(Box::new(start)))
    }

    /// The message for the agent, with its variables filled in. It is empty when there is none.
    async fn message(&self, moved: &Moved) -> Result<Message, Failure> {
        let (task, to_lane) = (&moved.task, &moved.to_lane);
        let column_message: Option<ColumnMessage> = {
            let repos = self.parts.repos.of(Some(&moved.project.id))?;
            let current = repos.tasks().get_by_id(&task.id)?;
            let is_disabled = current.as_ref().unwrap_or(task).automations_disabled;
            if can_task_run_automations(is_disabled).is_ok() {
                let rows = repos.automations().list_for_column(&to_lane.id)?;
                resolve_column_message(&rows, None, &Guards)
            } else {
                None
            }
        };
        let column_message = column_message.filter(|message| !message.guarded);
        let of_column = column_message
            .as_ref()
            .map(|message| message.message.as_str());
        let template = resolve_effective_auto_command(task.auto_command.as_deref(), of_column);
        let mut text = String::new();
        let mut has_template = false;
        if let Some(template) = template.filter(|template| !js::trim(template).is_empty()) {
            has_template = true;
            let project_path = moved.project.path.as_deref();
            let attachment_paths = {
                let repos = self.parts.repos.kept(&moved.project.id)?;
                repos.attachments().get_paths_for_task(&task.id)?
            };
            let task_move = TemplateMove {
                column: to_lane.name.clone(),
                from_column: moved.from_lane.as_ref().map(|lane| lane.name.clone()),
                to_column: Some(to_lane.name.clone()),
                trigger: AutomationTrigger::Enter,
            };
            let variables = &self.parts.variables;
            let mut vars = variables.of_move(
                &moved.project,
                task,
                &attachment_paths,
                &moved.base_branch,
                Some(&task_move),
            )?;
            if template_uses_var(template, TaskTemplateVarName::Attachments) {
                vars = variables
                    .with_attachments_on_host(
                        project_path,
                        &attachment_paths,
                        vars,
                        &self.stop.token,
                    )
                    .await?;
            }
            text = interpolate_task_template(template, &vars);
        }
        let sent_row = column_message.filter(|row| !text.is_empty() && template_is(row, task));
        Ok(Message {
            mode: sent_row
                .as_ref()
                .map_or(AutoCommandMode::Immediate, |row| mode_of(&row.mode)),
            row_id: sent_row.map(|row| row.id),
            text,
            has_template,
        })
    }

    fn injection_plan(
        &self,
        moved: &Moved,
        session_id: &str,
        project: Option<&Project>,
        auto_command: &str,
    ) -> Result<Option<InjectionPlan>, Failure> {
        let task = &moved.task;
        let agent = filled(task.agent.as_deref()).and_then(|name| self.parts.agents.get(name));
        let rows = self.parts.repos.rows(&moved.project.id);
        let project = project.map(defaults_of);
        Ok(prepare_injection_plan(&InjectionPlanInput {
            agent: agent.as_deref().map(|agent| agent as &dyn Agent),
            rows: Some(&rows),
            timers: &self.parts.timers,
            task,
            to_lane: Some(&moved.to_lane),
            project: project.as_ref(),
            auto_command: Some(auto_command),
            reported_effort: &resolve_reported_effort(&*self.parts.efforts, Some(session_id)),
            plan_mode: None,
        })?)
    }

    /// The agent runs on. It is given the column's settings and message, if there are any.
    async fn keep(
        &self,
        moved: &Moved,
        session_id: &str,
        project: Option<&Project>,
    ) -> Result<Planned, Failure> {
        let task = &moved.task;
        let message = self.message(moved).await?;
        if message.has_template && self.is_aborted() {
            return Ok(Planned::Settled(None));
        }
        let trimmed = js::trim(&message.text);
        let is_pasted = !trimmed.is_empty() && self.parts.messages.should_paste(trimmed);
        let typed = if is_pasted { "" } else { message.text.as_str() };
        let plan = self.injection_plan(moved, session_id, project, typed)?;
        let short_id = short(&task.id);
        if plan.is_none() && !is_pasted {
            tracing::info!(
                "[TASK_MOVE] Task {short_id} keeping active session alive (no model/effort/plan-mode change, same \
                 agent)."
            );
            return Ok(moved.settled());
        }
        let delivered = message
            .row_id
            .map(|row_id| (row_id, self.parts.repos.stamps.new_id()));
        let run_id = delivered.as_ref().map(|(_, run_id)| run_id.clone());
        let to_card = self.parts.reports_outcome(&moved.project.id, task);
        let to_row =
            self.parts
                .revising_sent_run(&moved.project.id, run_id, opened, to_card.clone());
        let commands = plan.as_ref().map_or(&[][..], |plan| &plan.sequence[..]);
        let texts: Vec<&str> = commands
            .iter()
            .map(|command| command.text.as_str())
            .collect();
        let injecting = format!(
            "[TASK_MOVE] Injecting {} command(s) for task {short_id} into running session{}: {}{}",
            texts.len(),
            if plan.as_ref().is_some_and(|plan| plan.verifier.is_some()) {
                " (with command verification)"
            } else {
                ""
            },
            texts.join(" | "),
            if is_pasted {
                let then = if texts.is_empty() { "" } else { ", then " };
                format!("{then}a {}-character message to paste", js::length(trimmed))
            } else {
                String::new()
            }
        );
        if let Some(plan) = plan {
            // The message is reported by its paste.
            let on_outcome = if is_pasted { to_card } else { to_row.clone() };
            self.type_plan(moved, session_id, plan, message.mode, on_outcome);
        }
        if is_pasted {
            let (task_id, pasted) = (task.id.clone(), trimmed.to_owned());
            let messages = &self.parts.messages;
            messages.paste_in_background(BackgroundPaste {
                task_id: task.id.clone(),
                session_id: session_id.to_owned(),
                message: trimmed.to_owned(),
                on_outcome: Box::new(move |sent| {
                    if let Err(error) = to_row(report_of_paste(&task_id, &pasted, sent)) {
                        let task = short(&task_id);
                        tracing::error!(
                            "[agent-message] Outcome handler threw for task {task}: {error}"
                        );
                    }
                }),
                accept_held: false,
                into_running_turn: messages.pastes_mid_turn(session_id, message.mode, false),
                source: PasteSource::Automation,
                on_entered: None,
            });
        }
        tracing::info!("{injecting}");
        Ok(Planned::Settled(Some(Box::new(EnterGroup {
            delivered,
            ..moved.enter()
        }))))
    }

    /// Types the commands of the plan. Those that do not arrive are sent again to a restarted agent.
    fn type_plan(
        &self,
        moved: &Moved,
        session_id: &str,
        plan: InjectionPlan,
        mode: AutoCommandMode,
        on_outcome: OnMessageOutcome,
    ) {
        if plan.sequence.is_empty() {
            return;
        }
        let task_id = &moved.task.id;
        let (mover, project, restarted) =
            (self.parts.clone(), moved.project.clone(), task_id.clone());
        let options = ScheduleKeystrokesOptions {
            verifier: plan.verifier,
            mode: Some(mode),
            escalate: Some(Rc::new(move |commands: Vec<String>| {
                let (mover, project, task_id) = (mover.clone(), project.clone(), restarted.clone());
                Box::pin(async move {
                    if filled(project.path.as_deref()).is_none() {
                        return Ok(false);
                    }
                    let _lock = mover.tasks.lock(&task_id).await;
                    let resume_prompt = commands.join("\n");
                    mover
                        .restarts
                        .resend(&project, &task_id, resume_prompt)
                        .await
                })
            })),
            on_outcome: Some(Rc::new(move |report| {
                if let Err(error) = on_outcome(report) {
                    tracing::error!("[TerminalSubmitScheduler] onOutcome handler threw: {error}");
                }
            })),
            ..ScheduleKeystrokesOptions::default()
        };
        let keystrokes = &self.parts.keystrokes;
        keystrokes.schedule(task_id, session_id, &plan.sequence, options);
    }
}

/// Whether what the agent is told is the column's own message. A task with a message of its own can have the
/// same one, and the original takes that for the column's.
fn template_is(row: &ColumnMessage, task: &Task) -> bool {
    resolve_effective_auto_command(task.auto_command.as_deref(), Some(&row.message))
        == Some(&row.message)
}

#[cfg(test)]
mod tests {
    use kangentic_shared_types::ColumnAutomation;
    use kangentic_transition_engine::spawn::column_strategy::RowGuards;
    use serde_json::json;

    use super::Guards;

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
