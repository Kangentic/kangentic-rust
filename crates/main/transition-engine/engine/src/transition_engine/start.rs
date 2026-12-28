//! A start of a task's agent, from finding its CLI to the row of its session.

use std::rc::Rc;

use kangentic_agent_common::agent::agent_cli_not_found::AgentCliNotFoundError;
use kangentic_agent_common::agent::cli_target::{
    CliPlace, CliTarget, cli_path_for_target, serialize_cli_target,
};
use kangentic_agent_launch::launch::FreshAgentSessionId;
use kangentic_agent_launch::prompt::{
    ExpiredConversationRecapInput, RecapMode, RecapTask, TemplateVars, command_line_length,
    map_handoff_session_path,
};
use kangentic_db_repositories::{AppliedSettings, SessionInput, TaskRepository};
use kangentic_pty_lifecycle::spawn::spawn_failure_handler::SpawnRequest;
use kangentic_shared_types::{
    ConversationExpiredNotice, LaunchStartPath, ResumeEvidenceSummary, SessionIdCreationOutcome,
    SessionRecordStatus, SessionStatus, SpawnSessionInputRestoredGrid, Task, TaskUpdateInput,
};

use super::early::Adoption;
use super::launch::{LaunchInput, ResolvedLaunch, SessionFacts, join_follow_up};
use super::outside::{AgentStart, FreshConversation, LaunchAgent, PulledFiles, RebuildCommand};
use super::{
    AgentStarts, SpawnOutcome, SpawnOverrides, StartConfig, StartError, StartOptions,
    StartOverReason, has_text, throw_if_called_off,
};
use crate::StoredMode;
use crate::agent_cwd::agent_cwd_for;
use crate::resume_conversation_guard::{
    ResumeConversation, ResumeConversationVerdict, assess_resume_conversation_with_evidence,
    owed_prompt_of, resolve_resume_lineage,
};
use crate::resume_cwd_migration::{ResumeFolders, migrate_resume_cwd_if_renamed};
use crate::resume_id_reconcile::{ResumeTarget, reconcile_resume_agent_session_id};
use crate::session_lifecycle::SessionRows;
use crate::spawn_intent::{SpawnIntent, SpawnIntentOptions, SpawnMode, resolve_spawn_intent};
use crate::spawn_preamble::resolve_effective_permission_mode;
use crate::task_update::no_change;
use crate::{given, short};

/// A new session, as its row says it.
pub(super) struct NewRecord<'a> {
    pub task_id: &'a str,
    pub agent_name: &'a str,
    pub agent: &'a dyn LaunchAgent,
    pub session_id: &'a str,
    pub status: SessionStatus,
    /// Its conversation has an id, and no agent ran in it yet.
    pub agent_not_run_yet: bool,
    pub retire_record_id: Option<&'a str>,
    pub isolated_swimlane_id: Option<&'a str>,
    pub agent_session_id: Option<String>,
    pub command: String,
    pub cwd: &'a str,
    pub permission_mode: &'a StoredMode,
    pub prompt: Option<&'a str>,
    pub cli_target: Option<&'a CliTarget>,
    pub overrides: &'a SpawnOverrides,
    pub start_head_sha: Option<String>,
    pub account_id: Option<String>,
    /// The column whose prompt waits for its turn with the session.
    pub prompt_owed_swimlane_id: Option<&'a str>,
}

/// What a start goes on with after the conversation was looked for.
struct Opening {
    intent: SpawnIntent,
    resumed_agent_session_id: Option<String>,
    evidence: Option<ResumeEvidenceSummary>,
    start_over: Option<StartOverReason>,
    recap_only: bool,
    owed_prompt_replayed: bool,
    expired_notice: Option<ConversationExpiredNotice>,
}

/// What does not change while the conversation is looked for.
struct Lookup<'a> {
    task: &'a Task,
    agent: &'a Rc<dyn LaunchAgent>,
    cwd: &'a str,
    project_id: &'a str,
    project_path: Option<&'a str>,
    /// The CLI that can stop a background session. `None` on a host.
    local_cli_path: Option<&'a str>,
    place: Option<&'a CliPlace>,
    intent: SpawnIntentOptions<'a>,
    handoff_prompt_prefix: Option<&'a str>,
    overrides: &'a SpawnOverrides,
}

impl AgentStarts {
    /// `executeSpawnAgent`: files that were copied from a host are let go when the start fails.
    pub(super) async fn start_agent(
        &self,
        config: StartConfig<'_>,
        task: &Task,
        vars: TemplateVars,
        options: StartOptions<'_>,
    ) -> Result<SpawnOutcome, StartError> {
        let mut pulled = None;
        let outcome = self
            .start_with_pull(&mut pulled, config, task, vars, options)
            .await;
        if outcome.is_err()
            && let Some(files) = pulled
        {
            files.abandon();
        }
        outcome
    }

    async fn start_with_pull(
        &self,
        pulled: &mut Option<Rc<dyn PulledFiles>>,
        start: StartConfig<'_>,
        task: &Task,
        mut vars: TemplateVars,
        options: StartOptions<'_>,
    ) -> Result<SpawnOutcome, StartError> {
        let StartOptions {
            resume_prompt,
            overrides,
            signal,
            ..
        } = options;
        let parts = &self.parts;
        let config = (parts.config)();
        let project_path = config.project_path.as_deref();
        let agent_name = options
            .agent_override
            .or(overrides.agent.as_deref())
            .or(start.agent)
            .unwrap_or(&config.default_agent);
        let agent = (parts.agents)(agent_name)
            .ok_or_else(|| StartError::UnknownAgent(agent_name.to_owned()))?;
        let cli_path_override = config
            .cli_path_overrides
            .get(agent_name)
            .and_then(Option::as_deref);
        let cwd = agent_cwd_for(
            task.worktree_path.as_deref(),
            project_path,
            &*parts.app_folder,
        );
        let cli = parts
            .hosts
            .find_cli(project_path, &cwd, &*agent, cli_path_override)
            .await?;
        throw_if_called_off(signal)?;
        let cli =
            cli.ok_or_else(|| AgentCliNotFoundError::new(agent_name, agent.display_name()))?;
        let cli_target = cli.cli_target.as_ref();
        let place = cli_target.map(CliTarget::place);
        match &cli.remote {
            Some(remote) => tracing::info!(
                "[spawnAgent] {agent_name} runs on host {} as {}",
                short(&remote.host_id),
                cli.cli_path
            ),
            None => tracing::info!(
                "[spawnAgent] {agent_name} CLI found at {} (v{})",
                cli.cli_path,
                cli.version.as_deref().unwrap_or("null")
            ),
        }
        let handoff_prompt_prefix =
            given(options.handoff_prompt_prefix).map(|prefix| match place {
                Some(_) => map_handoff_session_path(prefix, |path| {
                    cli_path_for_target(path, place, parts.disk.platform)
                }),
                None => prefix.to_owned(),
            });
        if cli.remote.is_some() {
            let local_paths = self.attachment_paths(&task.id)?;
            let text = vars.get("attachments").cloned();
            let on_host = parts
                .hosts
                .attachments_on_host(project_path, &local_paths, text, signal)
                .await?;
            if let Some(text) = on_host {
                vars.insert("attachments".to_owned(), text);
            }
        }
        let permission_mode = resolve_effective_permission_mode(
            task.permission_mode.as_ref(),
            options.permission_override,
            &config.permission_mode,
        );
        *pulled = parts
            .hosts
            .pull_files(agent.remote_files(), &cwd, place)
            .await?;
        agent.ensure_trust(&cwd, cli_target).await?;
        tracing::info!("[spawnAgent] Trust ensured for {cwd}");

        let isolated_swimlane_id = overrides.isolated_swimlane_id.as_deref();
        let lookup = Lookup {
            task,
            agent: &agent,
            cwd: &cwd,
            project_id: &config.project_id,
            project_path: given(project_path),
            local_cli_path: cli.remote.is_none().then_some(&*cli.cli_path),
            place,
            intent: SpawnIntentOptions {
                task_id: &task.id,
                session_type: agent.session_type(),
                isolated_swimlane_id,
                prompt_template: start.prompt_template,
                template_vars: &vars,
                resume_prompt,
                force_fresh: overrides.force_fresh,
            },
            handoff_prompt_prefix: handoff_prompt_prefix.as_deref(),
            overrides,
        };
        let Some(opening) = self.find_opening(&lookup).await? else {
            return Ok(SpawnOutcome {
                declined: true,
                ..SpawnOutcome::default()
            });
        };
        let Opening {
            intent,
            resumed_agent_session_id,
            evidence,
            start_over,
            recap_only,
            owed_prompt_replayed,
            expired_notice,
        } = opening;

        let can_resume = intent.mode == SpawnMode::Resume;
        let template_took_slot = !can_resume
            && !recap_only
            && !owed_prompt_replayed
            && has_text(resume_prompt)
            && given(start.prompt_template).is_some();
        let carried_follow_up = resume_prompt
            .filter(|_| template_took_slot && overrides.carried_message_joins_template);
        let opens_on_slash_command =
            given(intent.prompt.as_deref()).is_some_and(|prompt| (parts.is_slash_command)(prompt));
        let prompt_prefix = handoff_prompt_prefix
            .as_deref()
            .filter(|_| !opens_on_slash_command);
        if handoff_prompt_prefix.is_some() && opens_on_slash_command {
            tracing::info!(
                "[spawnAgent] Task {} opens on a slash command, so its prompt prefix is not sent.",
                short(&task.id)
            );
        }
        let base = LaunchInput {
            task_id: &task.id,
            agent_name,
            agent: &agent,
            detection_path: &cli.cli_path,
            cli_target,
            permission_mode: &permission_mode,
            cwd: &cwd,
            can_resume,
            pty_session_id: "",
            agent_session_id: None,
            prompt: None,
            prompt_follow_up: None,
            non_interactive: start.non_interactive.unwrap_or(false),
            overrides,
            retired_permission_mode: None,
        };
        if let Some(early_agent) = overrides
            .early_agent
            .as_ref()
            .filter(|early| !early.is_settled())
        {
            let opens_as_it_began =
                !can_resume && start_over.is_none() && !recap_only && prompt_prefix.is_none();
            if opens_as_it_began {
                let opening_prompt = match carried_follow_up {
                    Some(follow_up) => Some(join_follow_up(intent.prompt.as_deref(), follow_up)),
                    None => intent.prompt.clone(),
                };
                let unsent_prompt =
                    resume_prompt.filter(|_| template_took_slot && carried_follow_up.is_none());
                let adoption = Adoption {
                    retire_record_id: intent.retire_record_id.as_deref(),
                    isolated_swimlane_id,
                    opening_prompt,
                    unsent_prompt: unsent_prompt.map(str::to_owned),
                    signal,
                };
                if let Some(adopted) = self.adopt_early_agent(early_agent, base, adoption).await? {
                    return Ok(adopted);
                }
            }
            early_agent.discard().await;
        }
        let prompt = match (prompt_prefix, given(intent.prompt.as_deref())) {
            (Some(prefix), Some(prompt)) => Some(format!("{prefix}\n\n{prompt}")),
            (Some(prefix), None) => Some(prefix.to_owned()),
            (None, _) => intent.prompt.clone(),
        };
        let pty_session_id = parts.stamps.new_id();
        throw_if_called_off(signal)?;
        let resumed = resumed_agent_session_id.filter(|_| can_resume);
        let mut launch = self
            .resolve_launch(LaunchInput {
                pty_session_id: &pty_session_id,
                agent_session_id: resumed.as_deref(),
                prompt: prompt.as_deref(),
                prompt_follow_up: carried_follow_up,
                retired_permission_mode: intent
                    .retired_permission_mode
                    .as_deref()
                    .filter(|_| can_resume),
                ..base
            })
            .await?;
        let fresh = if can_resume {
            FreshAgentSessionId {
                agent_session_id: None,
                session_id_creation: SessionIdCreationOutcome::NotAsked,
            }
        } else {
            let conversation = FreshConversation {
                cli_path: &cli.cli_path,
                working_directory: &cwd,
                permission_mode: &permission_mode,
                non_interactive: start.non_interactive,
                prompt: launch.options.prompt.as_deref(),
                place,
                server: launch.options.execution_target.as_ref(),
                signal,
            };
            agent.fresh_session_id(conversation).await
        };
        let agent_session_id = if can_resume {
            resumed
        } else {
            fresh.agent_session_id
        };
        let minted_agent_session_id = !can_resume && agent_session_id.is_some();
        launch.options.session_id.clone_from(&agent_session_id);
        let server = launch.options.execution_target.clone();
        let abandon_fresh_session = || {
            let minted = given(agent_session_id.as_deref()).filter(|_| minted_agent_session_id);
            if let (Some(id), Some(server)) = (minted, &server) {
                agent.abandon_fresh_session(id, server);
            }
        };
        if signal.is_cancelled() {
            abandon_fresh_session();
        }
        throw_if_called_off(signal)?;
        tracing::info!(
            "[spawnAgent] task={} intent={} session={} agent={agent_name} ptySessionId={}{}{}{}",
            short(&task.id),
            if can_resume { "resume" } else { "fresh" },
            isolated_swimlane_id.unwrap_or("main"),
            short(&pty_session_id),
            named(" agentSessionId=", agent_session_id.as_deref().map(short)),
            named(" retiring=", intent.retire_record_id.as_deref().map(short)),
            named(" startOver=", start_over.map(StartOverReason::as_str)),
        );
        let prepared = match self.prepare_launch(&agent, &mut launch, signal).await {
            Ok(prepared) => prepared,
            Err(error) => {
                abandon_fresh_session();
                return Err(error);
            }
        };
        if let Some(files) = pulled
            && let Err(error) = files.push(&pty_session_id).await
        {
            parts
                .holds
                .release(Some(&*agent.parser()), &cwd, &pty_session_id);
            abandon_fresh_session();
            return Err(error.into());
        }
        let start_head_sha = self.start_head(isolated_swimlane_id, &cwd).await;

        tracing::info!("[spawnAgent] Spawning PTY session for {agent_name}...");
        let command = prepared.command.clone();
        let rebuild = rebuild_command(&agent, &launch);
        let account_id = launch
            .options
            .account
            .as_ref()
            .map(|account| account.id.clone());
        let resume_evidence =
            evidence
                .filter(|_| can_resume)
                .map(|evidence| ResumeEvidenceSummary {
                    account: Some(launch.resume_account),
                    ..evidence
                });
        let (prompt_kept_off, follow_up_joined) = (launch.prompt_kept_off, launch.follow_up_joined);
        let (prompt, opening_prompt) = (launch.prompt.take(), launch.opening_prompt);
        let mut input = launch.session_input(SessionFacts {
            agent: &*agent,
            project_id: &config.project_id,
            prepared,
            start_path: overrides.start_path.unwrap_or(if can_resume {
                LaunchStartPath::Resume
            } else {
                LaunchStartPath::Board
            }),
            session_id_creation: fresh.session_id_creation,
            minted_agent_session_id,
            cli_version: cli.version.clone(),
            isolated_swimlane_id,
        });
        input.opening_prompt = Some(opening_prompt);
        input.resume_evidence = Some(resume_evidence);
        input.restored_grid = intent
            .restored_grid
            .map(|grid| SpawnSessionInputRestoredGrid {
                cols: grid.cols,
                rows: grid.rows,
            });
        input.remote.clone_from(&cli.remote);
        let request = SpawnRequest {
            input,
            agent: Some(agent.parser()),
        };
        let start = AgentStart {
            request,
            rebuild: Some(rebuild),
        };
        let status = match parts.sessions.spawn(start).await {
            Ok(status) => status,
            Err(error) => {
                abandon_fresh_session();
                return Err(error.into());
            }
        };
        tracing::info!(
            "[spawnAgent] PTY session created: id={} status={status}",
            short(&pty_session_id)
        );
        let waits_with_its_prompt = can_resume
            && status == SessionStatus::Queued
            && !prompt_kept_off
            && given(prompt.as_deref()).is_some();
        self.commit_session_record(NewRecord {
            task_id: &task.id,
            agent_name,
            agent: &*agent,
            session_id: &pty_session_id,
            status,
            agent_not_run_yet: minted_agent_session_id && status != SessionStatus::Running,
            retire_record_id: intent.retire_record_id.as_deref(),
            isolated_swimlane_id,
            agent_session_id,
            command,
            cwd: &cwd,
            permission_mode: &permission_mode,
            prompt: prompt.as_deref(),
            cli_target,
            overrides,
            start_head_sha,
            account_id,
            prompt_owed_swimlane_id: waits_with_its_prompt.then_some(&*task.swimlane_id),
        })?;
        if recap_only {
            parts.app.mark_recap(&pty_session_id);
        }
        if let Some(notice) = expired_notice {
            parts.app.conversation_expired(notice);
        }
        if prompt_kept_off {
            parts.sessions.mark_idle(&pty_session_id);
        }
        let carried_message = resume_prompt
            .filter(|_| template_took_slot && !follow_up_joined)
            .map(str::to_owned);
        let (unsent_prompt, typed_opening) = match (prompt_kept_off, can_resume) {
            (true, false) => (carried_message, prompt),
            (true, true) => (prompt, None),
            (false, _) => (carried_message, None),
        };
        Ok(SpawnOutcome {
            start_over,
            recap_only,
            unsent_prompt,
            typed_opening,
            declined: false,
        })
    }

    /// Whether the start goes on with a conversation, and what it opens on. A conversation that is gone is not
    /// resumed: a new one takes its place, and says so. `None` for a start that was only to resume.
    async fn find_opening(&self, lookup: &Lookup<'_>) -> Result<Option<Opening>, StartError> {
        let parts = &self.parts;
        let intent_with = |force_fresh| {
            let options = SpawnIntentOptions {
                force_fresh,
                ..lookup.intent
            };
            let rows = &parts.rows;
            rows.sessions(|sessions| resolve_spawn_intent(Some(sessions), &options))
        };
        let intent = intent_with(lookup.intent.force_fresh)?;
        let mut opening = Opening {
            intent,
            resumed_agent_session_id: None,
            evidence: None,
            start_over: None,
            recap_only: false,
            owed_prompt_replayed: false,
            expired_notice: None,
        };
        let resume_only = lookup.overrides.resume_only;
        if opening.intent.mode != SpawnMode::Resume {
            return Ok((!resume_only).then_some(opening));
        }
        let project_path = Some(lookup.project_path.unwrap_or(lookup.cwd));
        let stop_background_session = {
            let (accounts, agent) = (Rc::clone(&parts.accounts), Rc::clone(lookup.agent));
            move |id: &str, cli_path: &str| accounts.stop_background_session(&agent, id, cli_path)
        };
        opening.resumed_agent_session_id = reconcile_resume_agent_session_id(ResumeTarget {
            agent: &**lookup.agent,
            disk: &parts.disk,
            record_id: opening.intent.retire_record_id.as_deref(),
            stored_agent_session_id: opening.intent.agent_session_id.as_deref(),
            cwd: opening.intent.resume_from_cwd.as_deref(),
            project_path,
            rows: Some(&parts.rows),
            place: lookup.place,
            cli_path: lookup.local_cli_path,
            stop_background_session: &stop_background_session,
        })
        .await;
        migrate_resume_cwd_if_renamed(ResumeFolders {
            agent: &**lookup.agent,
            platform: parts.disk.platform,
            agent_session_id: opening.resumed_agent_session_id.as_deref(),
            old_cwd: opening.intent.resume_from_cwd.as_deref(),
            new_cwd: lookup.cwd,
            project_path: lookup.project_path,
            place: lookup.place,
        })
        .await;
        let Some(resumed) = given(opening.resumed_agent_session_id.as_deref()).map(str::to_owned)
        else {
            return Ok(Some(opening));
        };
        let records = parts
            .rows
            .sessions(|sessions| sessions.list_for_task_newest_first(&lookup.task.id))?;
        let lineage = resolve_resume_lineage(
            &records,
            opening.intent.retire_record_id.as_deref(),
            &resumed,
        );
        let assessment = assess_resume_conversation_with_evidence(ResumeConversation {
            agent: &**lookup.agent,
            disk: &parts.disk,
            agent_session_id: &resumed,
            records: &lineage.lineage,
            cwd: lookup.cwd,
            project_path,
            place: Some(lookup.place),
            resume_from_cwd: opening.intent.resume_from_cwd.as_deref(),
        })
        .await;
        opening.evidence = assessment.evidence;
        if resume_only && assessment.verdict != ResumeConversationVerdict::Unknown {
            return Ok(None);
        }
        match assessment.verdict {
            ResumeConversationVerdict::Unknown => {}
            ResumeConversationVerdict::NeverStarted => {
                tracing::info!(
                    "[spawnAgent] Resume downgraded to fresh for task {}: agent session {} never wrote a conversation (session ended before its first turn)",
                    short(&lookup.task.id),
                    short(&resumed)
                );
                opening.start_over = Some(StartOverReason::NeverStarted);
                opening.intent = intent_with(true)?;
                let replaced = lookup.overrides.owed_prompt_opening.as_ref();
                if let Some(opening_of) = replaced.filter(|_| assessment.prompt_owed) {
                    opening.owed_prompt_replayed = true;
                    opening.intent.prompt = opening_of(owed_prompt_of(&lineage.lineage));
                }
            }
            ResumeConversationVerdict::Expired => {
                let last_active_at = lineage.last_active_at;
                tracing::info!(
                    "[spawnAgent] Resume replaced by a fresh session for task {}: the {} conversation {} is gone (last active {})",
                    short(&lookup.task.id),
                    lookup.agent.display_name(),
                    short(&resumed),
                    last_active_at.as_deref().unwrap_or("unknown")
                );
                opening.start_over = Some(StartOverReason::Expired);
                opening.intent = intent_with(true)?;
                let is_main = lookup.intent.isolated_swimlane_id.is_none();
                let own_prompt = given(opening.intent.prompt.as_deref()).filter(|_| !is_main);
                let recap = self
                    .recap(lookup, &resumed, last_active_at.clone(), own_prompt)
                    .await;
                opening.intent.prompt = Some(if is_main {
                    recap
                } else {
                    let pieces = [given(Some(&recap)), own_prompt];
                    pieces
                        .into_iter()
                        .flatten()
                        .collect::<Vec<_>>()
                        .join("\n\n")
                });
                opening.recap_only = is_main;
                opening.expired_notice = Some(ConversationExpiredNotice {
                    project_id: lookup.project_id.to_owned(),
                    task_id: lookup.task.id.clone(),
                    task_title: lookup.task.title.clone(),
                    last_active_at,
                });
            }
        }
        Ok(Some(opening))
    }

    /// The recap of a conversation that is gone. `own_prompt` is that of a column with its own conversation.
    async fn recap(
        &self,
        lookup: &Lookup<'_>,
        previous_agent_session_id: &str,
        last_active_at: Option<String>,
        own_prompt: Option<&str>,
    ) -> String {
        let task = lookup.task;
        let base_branch = lookup.intent.template_vars.get("baseBranch");
        let beside = [own_prompt, given(lookup.handoff_prompt_prefix)];
        let room = |text: &str| i64::try_from(command_line_length(text)).unwrap_or(i64::MAX) + 2;
        let input = ExpiredConversationRecapInput {
            task: RecapTask {
                id: task.id.clone(),
                title: task.title.clone(),
                description: task.description.clone(),
                pr_url: task.pr_url.clone(),
            },
            agent_display_name: lookup.agent.display_name().to_owned(),
            previous_agent_session_id: previous_agent_session_id.to_owned(),
            last_active_at,
            cwd: lookup.cwd.to_owned(),
            base_branch: given(base_branch.map(String::as_str))
                .unwrap_or("main")
                .to_owned(),
            mode: if lookup.intent.isolated_swimlane_id.is_none() {
                RecapMode::WholePrompt
            } else {
                RecapMode::Context
            },
            reserved_chars: beside.into_iter().flatten().map(room).sum(),
        };
        self.parts.app.expired_recap(&input).await
    }

    /// The commit a column's own conversation starts at. The task's conversation does not note one.
    pub(super) async fn start_head(
        &self,
        isolated_swimlane_id: Option<&str>,
        cwd: &str,
    ) -> Option<String> {
        isolated_swimlane_id?;
        // A start goes on without it.
        self.parts.app.start_head(cwd).await.unwrap_or_default()
    }

    /// Writes the session down, in the order the original does: a crash in between leaves what it left there.
    pub(super) fn commit_session_record(&self, record: NewRecord<'_>) -> Result<(), StartError> {
        let parts = &self.parts;
        let session_id = record.session_id;
        parts.rows.read(|connection, stamps| {
            TaskRepository::new(connection, stamps).update(TaskUpdateInput {
                session_id: Some(Some(session_id.to_owned())),
                agent: Some(Some(record.agent_name.to_owned())),
                ..no_change(record.task_id)
            })
        })?;
        if let Some(retired) = given(record.retire_record_id) {
            parts.rows.read(|connection, stamps| {
                let sessions =
                    &kangentic_db_repositories::SessionRepository::new(connection, stamps);
                SessionRows { sessions, stamps }.retire(retired)
            })?;
        }
        // Asked with the database let go, because the terminals have rows of their own to write.
        let transcript_path = parts.sessions.reported_transcript_path(session_id);
        parts.rows.read(|connection, stamps| {
            let sessions = kangentic_db_repositories::SessionRepository::new(connection, stamps);
            sessions.insert(SessionInput {
                id: session_id.to_owned(),
                task_id: record.task_id.to_owned(),
                session_type: record.agent.session_type().to_owned(),
                isolated_swimlane_id: record.isolated_swimlane_id.map(str::to_owned),
                agent_session_id: record.agent_session_id,
                command: record.command,
                cwd: record.cwd.to_owned(),
                permission_mode: Some(record.permission_mode.to_string()),
                prompt: record.prompt.map(str::to_owned),
                status: match record.status {
                    SessionStatus::Running => SessionRecordStatus::Running,
                    SessionStatus::Queued => SessionRecordStatus::Queued,
                    SessionStatus::Exited => SessionRecordStatus::Exited,
                    SessionStatus::Suspended => SessionRecordStatus::Suspended,
                },
                exit_code: None,
                started_at: stamps.now(),
                suspended_at: None,
                exited_at: None,
                suspended_by: None,
                cli_target: serialize_cli_target(record.cli_target.map(CliTarget::place)),
                start_head_sha: record.start_head_sha,
                transcript_path,
                account_id: record.account_id,
            })?;
            if record.agent_not_run_yet {
                sessions.mark_agent_never_ran(session_id)?;
            }
            if let Some(swimlane_id) = given(record.prompt_owed_swimlane_id) {
                sessions.mark_prompt_owed(session_id, swimlane_id)?;
            }
            Ok(())
        })?;
        if let Some(prompt) = given(record.prompt) {
            let project_id = (parts.config)().project_id;
            parts.app.note_typed(&project_id, session_id, prompt);
        }
        parts.sessions.reannounce_open_turn(session_id);
        let applied = AppliedSettings {
            model: Some(record.overrides.model.as_deref()),
            effort: Some(record.overrides.effort.as_deref()),
        };
        parts
            .rows
            .sessions(|sessions| sessions.update_applied_settings(session_id, applied))?;
        Ok(())
    }
}

/// Builds the same command with the settings the task has when its turn comes.
fn rebuild_command(agent: &Rc<dyn LaunchAgent>, launch: &ResolvedLaunch) -> RebuildCommand {
    let (agent, options) = (Rc::clone(agent), launch.options.clone());
    Rc::new(move |model, effort| {
        let mut options = options.clone();
        options.model = model.map(str::to_owned);
        options.effort = effort.map(str::to_owned);
        agent.build_command(&options)
    })
}

/// A piece of a log line that is left out without a value.
fn named(label: &str, value: Option<&str>) -> String {
    value.map_or_else(String::new, |value| format!("{label}{value}"))
}
