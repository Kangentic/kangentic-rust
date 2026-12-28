//! Builds the command of one session that starts with the app.

use std::rc::Rc;

use kangentic_agent_common::agent::cli_target::{
    CliTarget, serialize_cli_target, shell_for_target, to_stored_cli_target,
};
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_launch::launch::{resolve_execution_target, resolve_launch_options};
use kangentic_agent_launch::plan_approval::SpawnedSession;
use kangentic_agent_launch::prompt::{ExpiredConversationRecapInput, RecapMode, RecapTask};
use kangentic_browser_sessions::automation_config::resolve_browser_automation_config;
use kangentic_db_repositories::{SessionInput, TaskRepository};
use kangentic_pty_lifecycle::spawn::spawn_failure_handler::SpawnRequest;
use kangentic_shared_domain::js::first_units;
use kangentic_shared_types::{
    AgentAccountKind, AppConfig, LaunchStartPath, OpeningPromptDelivery, ResumeEvidenceSummary,
    Secret, SessionIdCreationOutcome, SessionRecord, SessionRecordStatus, SessionStatus,
    SpawnRemote, SpawnSessionInput, StoredCliTarget, Swimlane, Task,
};
use kangentic_transition_engine::StoredMode;
use kangentic_transition_engine::column_strategy::{apply_profile_to_lane, find_task_profile};
use kangentic_transition_engine::resume_conversation_guard::{
    LineageRecord, ResumeConversation, ResumeConversationVerdict,
    assess_resume_conversation_with_evidence, owed_prompt_of, resolve_resume_lineage,
};
use kangentic_transition_engine::resume_id_reconcile::{
    ResumeTarget, reconcile_resume_agent_session_id,
};
use kangentic_transition_engine::resume_prompt_delivery::resume_prompt_rides_command_line;
use kangentic_transition_engine::session_paths::session_output_paths;
use kangentic_transition_engine::spawn_intent::is_resume_eligible;
use kangentic_transition_engine::spawn_preamble::{
    KeepsModeInput, PreambleFacts, keeps_session_permission_mode, project_model_defaults_apply,
    resolve_effective_permission_mode, run_spawn_preamble,
};
use kangentic_transition_engine::transition_engine::{
    FreshConversation, LaunchAgent, PulledFiles, ResumedConversation, SpawnCommandOptions,
    StartOverReason,
};
use tokio_util::sync::CancellationToken;

use super::error::StartupError;
use super::outside::{Recap, StartedSession, StartupParts, StartupProject};
use kangentic_accounts::identity::filled;

/// The conversation a start goes on with, from the record that names it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StartupResume {
    pub agent_session_id: String,
    pub record_id: Option<String>,
    pub record_cwd: Option<String>,
    pub record_permission_mode: Option<String>,
    /// `None` when the record's agent is not known, and then it counts as the task's agent.
    pub session_type: Option<String>,
    pub isolated_swimlane_id: Option<String>,
    /// The message of the column that the session still waited for.
    pub owed_prompt: Option<String>,
}

impl StartupResume {
    /// `startupResumeOf`. `None` for a record with no conversation to go on with.
    #[must_use]
    pub fn of(record: Option<&SessionRecord>) -> Option<Self> {
        let record = record.filter(|record| is_resume_eligible(Some(record)))?;
        let agent_session_id = filled(record.agent_session_id.as_deref())?;
        Some(Self {
            agent_session_id: agent_session_id.to_owned(),
            record_id: Some(record.id.clone()),
            record_cwd: Some(record.cwd.clone()),
            record_permission_mode: record.permission_mode.clone(),
            session_type: Some(record.session_type.clone()),
            isolated_swimlane_id: record.isolated_swimlane_id.clone(),
            owed_prompt: None,
        })
    }
}

/// What is prepared, and with what.
pub struct PrepareInput<'a> {
    /// Gets the settings that a first start locks in.
    pub task: &'a mut Task,
    pub swimlane: Option<&'a Swimlane>,
    pub cwd: &'a str,
    pub project: &'a StartupProject,
    pub config: &'a AppConfig,
    pub shell: &'a str,
    pub resume: Option<StartupResume>,
    pub recap: &'a Recap,
    pub board_default_base_branch: Option<&'a str>,
    pub has_session_record: bool,
}

/// A session that is ready to start.
pub struct PreparedSpawn {
    pub adapter: Rc<dyn LaunchAgent>,
    pub agent: String,
    pub command: String,
    pub cwd: String,
    pub session_record_id: String,
    pub agent_session_id: Option<String>,
    pub session_id_creation: SessionIdCreationOutcome,
    /// The conversation is new, and its id was made before the start.
    pub minted_agent_session_id: bool,
    pub permission_mode: StoredMode,
    pub status_output_path: String,
    pub events_output_path: String,
    pub extra_env: Option<Environment>,
    pub account_id: Option<String>,
    pub account_kind: Option<AgentAccountKind>,
    pub applied_model: Option<String>,
    pub applied_effort: Option<String>,
    pub shell: String,
    pub cli_target: Option<StoredCliTarget>,
    /// [`cli_target`](Self::cli_target), as a session's row holds it.
    pub cli_target_text: Option<String>,
    pub remote: Option<SpawnRemote>,
    pub resumed: bool,
    /// The agent's own record, when the one asked for was another agent's.
    pub rematched_record_id: Option<String>,
    pub prompt: Option<String>,
    pub owed_prompt_replayed: bool,
    pub start_over: Option<StartOverReason>,
    pub expired_last_active_at: Option<String>,
    pub input_in_alternate_screen: bool,
    pub agent_cli_version: Option<String>,
    pub agent_cli_path: String,
    pub resume_evidence: Option<ResumeEvidenceSummary>,
}

/// Why nothing was prepared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrepareRefusal {
    UnknownAgent,
    CliNotFound,
    /// The column's message that is still owed can only be typed, which waits for a Resume.
    OwedPromptTyped,
}

impl PrepareRefusal {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UnknownAgent => "unknown-agent",
            Self::CliNotFound => "cli-not-found",
            Self::OwedPromptTyped => "owed-prompt-typed",
        }
    }
}

pub(super) fn short(id: &str) -> &str {
    first_units(id, 8)
}

/// `prepareAgentSpawn`. What it copied from a host is let go when it fails.
///
/// # Errors
/// When a step of it fails. From the moment the command is there, its hooks are let go then too.
pub async fn prepare_agent_spawn(
    parts: &StartupParts,
    input: PrepareInput<'_>,
) -> Result<Result<Box<PreparedSpawn>, PrepareRefusal>, StartupError> {
    let mut pulled = None;
    let prepared = prepare(parts, input, &mut pulled).await;
    if let (Err(_), Some(pulled)) = (&prepared, &pulled) {
        pulled.abandon();
    }
    prepared
}

/// What became of the conversation that was asked for.
#[derive(Default)]
struct Opening {
    resumes: bool,
    start_over: Option<StartOverReason>,
    prompt: Option<String>,
    expired_last_active_at: Option<String>,
    evidence: Option<ResumeEvidenceSummary>,
}

#[expect(
    clippy::too_many_lines,
    reason = "one step after the other, and most need what the ones before found"
)]
async fn prepare(
    parts: &StartupParts,
    input: PrepareInput<'_>,
    pulled: &mut Option<Rc<dyn PulledFiles>>,
) -> Result<Result<Box<PreparedSpawn>, PrepareRefusal>, StartupError> {
    let PrepareInput {
        task,
        cwd,
        project,
        config,
        ..
    } = input;
    let settings = &config.agent;
    let defaults = &project.defaults;
    let profile = find_task_profile(
        &project.profiles,
        task.profile_id.as_deref(),
        Some(&task.id),
    );
    let lane = apply_profile_to_lane(input.swimlane, profile, None);
    let lane = lane.as_deref();
    let facts = PreambleFacts {
        has_session_record: input.has_session_record,
        settings_lane: lane,
        project: Some(defaults),
        global_permission_mode: &|| settings.permission_mode.clone(),
    };
    let resolution = run_spawn_preamble(task, &facts, lane, |update| {
        parts.rows.read(|connection, stamps| {
            TaskRepository::new(connection, stamps)
                .update(update)
                .map(drop)
        })
    })?;
    let agent = resolution.agent;
    let task: &Task = task;
    let Some(adapter) = (parts.agents)(&agent) else {
        parts.count_spawn_failure(&agent, "unknown_agent");
        return Ok(Err(PrepareRefusal::UnknownAgent));
    };
    let (resume, rematched_record_id) = resume_for_agent(parts, input.resume, &*adapter, &task.id)?;
    let project_fallback = project_model_defaults_apply(&agent, defaults.default_agent.as_deref());
    let cli_path_override = settings.cli_paths.get(&agent).and_then(Option::as_deref);
    let cli = parts
        .hosts
        .find_cli(Some(&project.path), cwd, &*adapter, cli_path_override)
        .await?;
    let Some(cli) = cli else {
        parts.count_spawn_failure(&agent, "cli_not_found");
        return Ok(Err(PrepareRefusal::CliNotFound));
    };
    let place = cli.cli_target.as_ref().map(CliTarget::place);
    let shell = shell_for_target(place).unwrap_or_else(|| input.shell.to_owned());
    let host_files = parts
        .hosts
        .pull_files(adapter.remote_files(), cwd, place)
        .await?;
    pulled.clone_from(&host_files);
    adapter.ensure_trust(cwd, cli.cli_target.as_ref()).await?;
    let lane_mode = lane.and_then(|lane| lane.permission_mode.as_ref());
    let permission_mode = resolve_effective_permission_mode(
        task.permission_mode.as_ref(),
        lane_mode,
        &settings.permission_mode,
    );

    let resumed_id = match &resume {
        Some(resume) => {
            let stop = {
                let (accounts, adapter) = (Rc::clone(&parts.accounts), Rc::clone(&adapter));
                move |id: &str, cli_path: &str| {
                    accounts.stop_background_session(&adapter, id, cli_path)
                }
            };
            let target = ResumeTarget {
                agent: &*adapter,
                disk: &parts.disk,
                record_id: resume.record_id.as_deref(),
                stored_agent_session_id: Some(&resume.agent_session_id),
                cwd: Some(resume.record_cwd.as_deref().unwrap_or(cwd)),
                project_path: Some(&project.path),
                rows: Some(&parts.rows),
                place,
                cli_path: cli.remote.is_none().then_some(cli.cli_path.as_str()),
                stop_background_session: &stop,
            };
            reconcile_resume_agent_session_id(target).await
        }
        None => None,
    };
    let mut opening = Opening {
        resumes: resume.is_some(),
        ..Opening::default()
    };
    if let (Some(resume), Some(resumed_id)) = (&resume, filled(resumed_id.as_deref())) {
        let records = parts
            .rows
            .sessions(|sessions| sessions.list_for_task_newest_first(&task.id))?;
        let found = resolve_resume_lineage(&records, resume.record_id.as_deref(), resumed_id);
        let conversation = ResumeConversation {
            agent: &*adapter,
            disk: &parts.disk,
            agent_session_id: resumed_id,
            records: &found.lineage,
            cwd,
            project_path: Some(&project.path),
            place: Some(place),
            resume_from_cwd: resume.record_cwd.as_deref(),
        };
        let assessed = assess_resume_conversation_with_evidence(conversation).await;
        opening.evidence = assessed.evidence;
        match assessed.verdict {
            ResumeConversationVerdict::Unknown => {}
            ResumeConversationVerdict::NeverStarted => {
                tracing::info!(
                    "[SESSION_RECOVERY] Resume downgraded to fresh for task {}: agent session {} never wrote a conversation",
                    short(&task.id),
                    short(resumed_id)
                );
                opening.resumes = false;
                opening.start_over = Some(StartOverReason::NeverStarted);
                let launch = found.lineage.first().and_then(LineageRecord::row);
                let launch_failed =
                    launch.and_then(|record| filled(record.launch_failed_at.as_deref()));
                if (launch_failed.is_some() || assessed.prompt_owed)
                    && !adapter.types_fresh_prompt()
                {
                    opening.prompt = filled(owed_prompt_of(&found.lineage)).map(str::to_owned);
                }
            }
            ResumeConversationVerdict::Expired => {
                opening.resumes = false;
                opening.start_over = Some(StartOverReason::Expired);
                opening
                    .expired_last_active_at
                    .clone_from(&found.last_active_at);
                tracing::info!(
                    "[SESSION_RECOVERY] Resume replaced by a fresh session for task {}: the {} conversation {} is gone",
                    short(&task.id),
                    adapter.display_name(),
                    short(resumed_id)
                );
                if !adapter.types_fresh_prompt() {
                    let base_branch = filled(task.base_branch.as_deref())
                        .or_else(|| filled(input.board_default_base_branch))
                        .or_else(|| filled(Some(&config.git.default_base_branch)))
                        .unwrap_or("main");
                    let recap = (input.recap)(ExpiredConversationRecapInput {
                        task: RecapTask {
                            id: task.id.clone(),
                            title: task.title.clone(),
                            description: task.description.clone(),
                            pr_url: task.pr_url.clone(),
                        },
                        agent_display_name: adapter.display_name().to_owned(),
                        previous_agent_session_id: resumed_id.to_owned(),
                        last_active_at: found.last_active_at,
                        cwd: cwd.to_owned(),
                        base_branch: base_branch.to_owned(),
                        mode: RecapMode::WholePrompt,
                        reserved_chars: 0,
                    });
                    opening.prompt = Some(recap.await);
                }
            }
        }
    }
    let Opening {
        resumes,
        start_over,
        mut prompt,
        expired_last_active_at,
        evidence,
    } = opening;
    let owed_prompt = resume
        .as_ref()
        .and_then(|resume| resume.owed_prompt.as_deref());
    // As in the original, an empty message counts as replayed, though there is nothing to replay.
    let is_replayed = owed_prompt.is_some() && resumes;
    let owed_prompt = filled(owed_prompt);
    let replayed_prompt = owed_prompt.filter(|_| resumes);
    if let Some(replayed) = replayed_prompt {
        prompt = Some(replayed.to_owned());
    }
    if let (Some(_), Some(reason)) = (owed_prompt, start_over) {
        tracing::info!(
            "[SESSION_RECOVERY] Task {} owed its column's message, dropped by a {} start-over",
            short(&task.id),
            reason.as_str()
        );
    }

    let launch = parts
        .shims
        .resolve(&cli.cli_path, Some(&shell), prompt.as_deref())
        .await;
    if let Some(replayed) = replayed_prompt
        && !resume_prompt_rides_command_line(
            adapter.resume_prompt_delivery(),
            replayed,
            launch.strategy,
            Some(&shell),
        )
    {
        tracing::info!(
            "[SESSION_RECOVERY] Task {} owes its column's message, which its {} resume command cannot carry; left for Resume",
            short(&task.id),
            adapter.display_name()
        );
        return Ok(Err(PrepareRefusal::OwedPromptTyped));
    }

    let server =
        resolve_execution_target(&agent, &settings.execution_servers, &settings.execution)?;
    let (agent_session_id, session_id_creation) = if resumes {
        (resumed_id, SessionIdCreationOutcome::NotAsked)
    } else {
        let fresh = adapter
            .fresh_session_id(FreshConversation {
                cli_path: &cli.cli_path,
                working_directory: cwd,
                permission_mode: &permission_mode,
                non_interactive: None,
                prompt: launch.prompt.as_deref(),
                place,
                server: server.as_ref(),
                signal: &CancellationToken::new(),
            })
            .await;
        (fresh.agent_session_id, fresh.session_id_creation)
    };

    let session_record_id = parts.stamps.new_id();
    let session_dir =
        parts
            .platform()
            .join(&[&project.path, ".kangentic", "sessions", &session_record_id]);
    make_folder(parts, &session_dir).await?;
    let paths = session_output_paths(parts.platform(), &session_dir);
    let plan_approvals = &parts.holds.plan_approvals;
    let approves_plans = adapter.supports_plan_auto_approval();
    let bypass_available = plan_approvals.needs_bypass(
        Some(&permission_mode),
        approves_plans,
        &project.id,
        &task.id,
    );
    // The logins are on this computer, and an agent on a host runs on the one it finds there.
    let (conversation_account, account) = if cli.cli_target.is_some() {
        (None, None)
    } else {
        let records = if resumes {
            parts
                .rows
                .sessions(|sessions| sessions.list_for_task_newest_first(&task.id))?
        } else {
            Vec::new()
        };
        let conversation =
            parts
                .accounts
                .conversation_account(&records, agent_session_id.as_deref(), resumes);
        let resumed = filled(agent_session_id.as_deref()).filter(|_| resumes);
        let account = parts
            .accounts
            .resolve(
                &agent,
                None,
                conversation.as_ref().map(Option::as_deref),
                resumed.map(|agent_session_id| ResumedConversation {
                    agent_session_id,
                    cwd,
                }),
            )
            .await;
        (conversation, account)
    };
    let lane_model = lane.and_then(|lane| lane.model_override.clone());
    let lane_effort = lane.and_then(|lane| lane.effort_override.clone());
    let or_default = |chosen: Option<String>, default: &Option<String>| {
        chosen.or_else(|| default.clone().filter(|_| project_fallback))
    };
    let server_url = project.mcp.as_ref().map(|mcp| mcp.url.as_str());
    let options = SpawnCommandOptions {
        agent_path: launch.agent_path.clone(),
        task_id: task.id.clone(),
        prompt: launch.prompt,
        cwd: cwd.to_owned(),
        permission_mode: permission_mode.clone(),
        project_root: Some(project.path.clone()),
        session_id: agent_session_id.clone(),
        resume: resumes,
        non_interactive: false,
        status_output_path: paths.status_output_path.clone(),
        events_output_path: paths.events_output_path.clone(),
        shell: shell.clone(),
        mcp_server_enabled: Some(config.mcp_server.enabled),
        browser_automation_enabled: Some(
            resolve_browser_automation_config(config.browser_automation.as_ref()).enabled,
        ),
        mcp_server_url: parts.app.caller_url(server_url, &session_record_id),
        mcp_server_token: project.mcp.as_ref().map(|mcp| mcp.token.clone()),
        model: or_default(
            task.model_override.clone().or(lane_model),
            &defaults.default_model,
        ),
        effort: or_default(
            task.effort_override.clone().or(lane_effort),
            &defaults.default_effort,
        ),
        execution_target: server,
        launch_options: resolve_launch_options(
            adapter.name(),
            adapter.launch_options(),
            &settings.launch_options,
        ),
        task_process_tag: task.id.clone(),
        pty_session_id: session_record_id.clone(),
        bypass_available,
        keep_session_permission_mode: keeps_session_permission_mode(&KeepsModeInput {
            is_resume: resumes,
            same_column_resume: true,
            adapter_restores: adapter.restores_permission_mode_on_resume(),
            column_mode: permission_mode.clone(),
            last_launched_mode: resume
                .as_ref()
                .and_then(|resume| resume.record_permission_mode.clone()),
        }),
        cli_target: cli.cli_target.clone(),
        account,
        session_start_context: None,
    };
    // As in the original, a command that cannot be built leaves a new conversation on its agent server.
    let command = adapter.build_command(&options)?;
    let spawned = SpawnedSession {
        session_dir,
        bypass_available,
    };
    plan_approvals.note(&session_record_id, spawned);
    let let_go = || {
        parts
            .holds
            .release(Some(&*adapter.parser()), cwd, &session_record_id);
        if let (false, Some(id), Some(server)) = (
            resumes,
            filled(agent_session_id.as_deref()),
            &options.execution_target,
        ) {
            adapter.abandon_fresh_session(id, server);
        }
    };
    let account = options.account.as_ref();
    let extra_env = match adapter.build_env(&options) {
        Ok(env) => parts.accounts.session_env(env, account),
        Err(error) => {
            let_go();
            return Err(error.into());
        }
    };
    if let Some(host_files) = &host_files
        && let Err(error) = host_files.push(&session_record_id).await
    {
        let_go();
        return Err(error.into());
    }
    let resume_evidence = evidence.filter(|_| resumes).map(|evidence| {
        let ran_on = conversation_account.as_ref().map(Option::as_deref);
        ResumeEvidenceSummary {
            account: Some(parts.accounts.resume_match(ran_on, account)),
            ..evidence
        }
    });
    Ok(Ok(Box::new(PreparedSpawn {
        minted_agent_session_id: !resumes && agent_session_id.is_some(),
        input_in_alternate_screen: adapter.first_prompt_may_be_typed(&options),
        owed_prompt_replayed: is_replayed,
        account_id: account.map(|account| account.id.clone()),
        account_kind: account.map(|account| account.kind),
        applied_model: options.model.clone(),
        applied_effort: options.effort.clone(),
        cli_target: place.map(to_stored_cli_target),
        cli_target_text: serialize_cli_target(place),
        agent_cli_path: launch.agent_path,
        agent_cli_version: cli.version,
        remote: cli.remote,
        cwd: cwd.to_owned(),
        status_output_path: paths.status_output_path,
        events_output_path: paths.events_output_path,
        resumed: resumes,
        adapter,
        agent,
        command,
        session_record_id,
        agent_session_id,
        session_id_creation,
        permission_mode,
        extra_env,
        shell,
        rematched_record_id,
        prompt,
        start_over,
        expired_last_active_at,
        resume_evidence,
    })))
}

async fn make_folder(parts: &StartupParts, folder: &str) -> Result<(), StartupError> {
    let (files, folder) = (parts.disk.files.clone(), folder.to_owned());
    let made = tokio::task::spawn_blocking(move || files.create_directories(&folder)).await;
    made.map_err(std::io::Error::other)
        .flatten()
        .map_err(StartupError::SessionFolder)
}

/// `resumeForAgent`: the agent's own conversation on the same track, when the record is another agent's.
fn resume_for_agent(
    parts: &StartupParts,
    resume: Option<StartupResume>,
    adapter: &dyn LaunchAgent,
    task_id: &str,
) -> Result<(Option<StartupResume>, Option<String>), StartupError> {
    let session_type = adapter.session_type();
    let is_other = |resume: &StartupResume| {
        let recorded = resume.session_type.as_deref();
        recorded.is_some_and(|recorded| recorded != session_type)
    };
    let Some(other) = resume.as_ref().filter(|resume| is_other(resume)) else {
        return Ok((resume, None));
    };
    let track = other.isolated_swimlane_id.as_deref();
    let record = parts.rows.sessions(|sessions| {
        sessions.get_latest_for_task_by_type_and_isolation(task_id, session_type, track)
    })?;
    let own = StartupResume::of(record.as_ref());
    let outcome = if own.is_some() {
        format!(
            "resuming {}'s own conversation on that track",
            adapter.name()
        )
    } else {
        "starting fresh".to_owned()
    };
    tracing::info!(
        "[SESSION_RECOVERY] Task {} runs {}, but its record is {}: {outcome}",
        short(task_id),
        adapter.name(),
        other.session_type.as_deref().unwrap_or_default()
    );
    let own = own.map(|own| StartupResume {
        owed_prompt: filled(other.owed_prompt.as_deref()).map(str::to_owned),
        ..own
    });
    let record_id = own.as_ref().and_then(|own| own.record_id.clone());
    Ok((own, record_id))
}

impl PreparedSpawn {
    /// What the session manager starts. A resume adds what it knows of the old session.
    pub(super) fn request(
        &self,
        project_id: &str,
        task_id: &str,
        isolated_swimlane_id: Option<&str>,
    ) -> SpawnRequest {
        let opening_prompt = if filled(self.prompt.as_deref()).is_some() {
            OpeningPromptDelivery::CommandLine
        } else {
            OpeningPromptDelivery::None
        };
        let env = self.extra_env.as_ref().map(|env| {
            let secret = |(name, value): (&String, &String)| (name.clone(), Secret(value.clone()));
            env.iter().map(secret).collect()
        });
        let input = SpawnSessionInput {
            id: Some(self.session_record_id.clone()),
            task_id: task_id.to_owned(),
            project_id: project_id.to_owned(),
            command: self.command.clone(),
            cwd: self.cwd.clone(),
            start_path: LaunchStartPath::StartupRecovery,
            opening_prompt: Some(opening_prompt),
            session_id_creation: Some(self.session_id_creation),
            minted_agent_session_id: Some(self.minted_agent_session_id),
            agent_cli_version: Some(self.agent_cli_version.clone()),
            agent_cli_path: Some(Some(self.agent_cli_path.clone())),
            resume_evidence: Some(self.resume_evidence.clone()),
            env,
            status_output_path: Some(self.status_output_path.clone()),
            events_output_path: Some(self.events_output_path.clone()),
            agent_name: Some(self.adapter.name().to_owned()),
            account_id: Some(self.account_id.clone()),
            account_kind: Some(self.account_kind.map(Into::into)),
            permission_mode: Some(Some(self.permission_mode.clone())),
            exit_sequence: Some(self.adapter.exit_sequence()),
            agent_session_id: Some(self.agent_session_id.clone()),
            isolated_swimlane_id: Some(isolated_swimlane_id.map(str::to_owned)),
            shell: Some(self.shell.clone()),
            cli_target: Some(self.cli_target.clone()),
            remote: self.remote.clone(),
            input_in_alternate_screen: Some(self.input_in_alternate_screen),
            resuming: None,
            resumed_by: None,
            seed_idle: None,
            restored_grid: None,
            transient: None,
            workflow_id: None,
            shell_for: None,
            design_agent_for: None,
            design_agent_last_turn_ms: None,
            process_tag: None,
            command_terminal_slot: None,
            command_terminal_branch: None,
            cols: None,
            rows: None,
            has_user_input: None,
            hidden_until_adopted: None,
        };
        SpawnRequest {
            input,
            agent: Some(self.adapter.parser()),
        }
    }

    /// The row of the session that was started.
    pub(super) fn row(
        &self,
        started: &StartedSession,
        task_id: &str,
        isolated_swimlane_id: Option<&str>,
        started_at: String,
    ) -> SessionInput {
        let status = if started.status == SessionStatus::Queued {
            SessionRecordStatus::Queued
        } else {
            SessionRecordStatus::Running
        };
        SessionInput {
            id: started.id.clone(),
            task_id: task_id.to_owned(),
            session_type: self.adapter.session_type().to_owned(),
            isolated_swimlane_id: isolated_swimlane_id.map(str::to_owned),
            agent_session_id: self.agent_session_id.clone(),
            command: self.command.clone(),
            cwd: self.cwd.clone(),
            permission_mode: Some(self.permission_mode.as_str().to_owned()),
            prompt: None,
            status,
            exit_code: None,
            started_at,
            suspended_at: None,
            exited_at: None,
            suspended_by: None,
            cli_target: self.cli_target_text.clone(),
            start_head_sha: None,
            transcript_path: None,
            account_id: self.account_id.clone(),
        }
    }

    /// The agent has not run yet, though its conversation has an id.
    pub(super) fn never_ran(&self, started: &StartedSession) -> bool {
        self.minted_agent_session_id && started.status != SessionStatus::Running
    }

    pub(super) fn release(&self, parts: &StartupParts) {
        let parser = self.adapter.parser();
        parts
            .holds
            .release(Some(&*parser), &self.cwd, &self.session_record_id);
    }
}
