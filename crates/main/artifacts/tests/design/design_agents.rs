//! The start and the end of a Design agent. The cases are the ones of `design-agent.test.ts`.

use std::slice::from_ref;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, CliTarget, SshCliPlace};
use kangentic_agent_common::files::Files as _;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ReportDetails, ReportLevel};
use kangentic_artifacts::artifacts::design_agent::{CLOSED_CHECK, DesignAgentStarter};
use kangentic_artifacts::artifacts::design_agent_prompt::{
    DESIGN_AGENT_PROMPT, DESIGN_AGENT_REMINDER,
};
use kangentic_artifacts::artifacts::outside::{CommandConversation, DesignAccount, TurnWrite};
use kangentic_database::SystemStamps;
use kangentic_db_repositories::DesignAgentUsageRepository;
use kangentic_shared_types::{
    ActivityState, AgentAccountKind, ProjectRemote, RendererChoiceSource, SessionIdCreationOutcome,
    SessionStatus, SessionUsage, StoredCliTarget,
};
use serde_json::{Value, json};

use super::artifact_app::{FakeSessions, PROJECT};
use super::design_agent_app::{ROOT, Rig, SESSIONS, gate, refusal, settle, until};
use super::lines::Lines;

const MOVED_ON: &str = "The task moved on before its Design agent started.";
const EXITED: &str = "The Design agent exited as it started.";
const STARTING: &str = "The agent is still starting. Try again in a moment.";
const WAITING: &str = "The Design agent is waiting for an answer in its terminal.";

/// A start that stalls names both in its report.
#[tokio::test]
async fn a_start_carries_which_screen_its_agent_draws_in_and_who_chose_it() {
    for (draws_fullscreen, chosen_by) in [
        (false, RendererChoiceSource::Settings),
        (true, RendererChoiceSource::Default),
    ] {
        let rig = Rig::new();
        let task = rig.databases.add_task();
        rig.choose(json!({ "agent": "claude" }));
        rig.designer
            .change(|facts| facts.renderer = Some((draws_fullscreen, chosen_by)));
        rig.start(&task).await.unwrap();
        let [input] = &rig.spawned()[..] else {
            panic!("one spawn");
        };
        assert_eq!(input.input_in_alternate_screen, Some(draws_fullscreen));
        assert_eq!(input.renderer_from, Some(Some(chosen_by)));
    }
}

#[tokio::test]
async fn starts_nothing_when_no_design_agent_is_set() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    rig.choose_none();
    let session = rig
        .agents
        .session_for(PROJECT, &task, DesignAgentStarter::View)
        .await;
    assert_eq!(session.unwrap(), None);
    assert!(rig.places.questions.lock().unwrap().is_empty());
    assert!(!rig.agents.is_set(PROJECT).unwrap());
}

#[tokio::test]
async fn starts_a_hidden_session_in_the_worktree_under_a_made_up_task() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    let worktree = format!("{ROOT}/.kangentic/worktrees/1");
    rig.put_in_worktree(&task, &worktree);
    rig.choose(json!({ "agent": "claude", "permissionMode": "acceptEdits" }));
    let session = rig.start(&task).await.unwrap();

    let [input] = &rig.spawned()[..] else {
        panic!("one spawn");
    };
    assert_eq!(input.id.as_ref(), Some(&session));
    assert!(input.task_id != task && !input.task_id.is_empty());
    let folder = format!("{SESSIONS}/{session}");
    let conversation = input.agent_session_id.clone().flatten().unwrap();
    // Every member the original's input has here.
    let expected = json!({
        "id": session,
        "taskId": input.task_id,
        "projectId": PROJECT,
        "command": "claude --fake",
        "cwd": worktree,
        "startPath": "design_agent",
        "openingPrompt": "none",
        "sessionIdCreation": "not_asked",
        "agentCliVersion": "1.0.0",
        "agentCliPath": "/bin/claude",
        "statusOutputPath": format!("{folder}/status.json"),
        "eventsOutputPath": format!("{folder}/events.jsonl"),
        "transient": true,
        "processTag": task,
        "designAgentFor": task,
        "agentName": "claude",
        "accountId": null,
        "accountKind": null,
        "permissionMode": "acceptEdits",
        "inputInAlternateScreen": false,
        "rendererFrom": null,
        "exitSequence": ["\u{3}"],
        "agentSessionId": conversation,
        "shell": "bash",
        "cliTarget": null,
    });
    assert_eq!(serde_json::to_value(input).unwrap(), expected);

    let [command] = &rig.commands()[..] else {
        panic!("one command");
    };
    assert_eq!(command.task_process_tag, task);
    assert_eq!(command.session_id, session);
    assert_eq!(command.task_id, input.task_id);
    assert_eq!(command.cwd, worktree);
    assert_eq!(command.project_root, ROOT);
    let url = format!("http://127.0.0.1:5555/mcp/{PROJECT}?caller={session}");
    assert_eq!(command.tool_server.url, url);
    assert_eq!(
        command.edit_folders,
        [format!("{worktree}/.kangentic/drawings/{task}")]
    );
    let fresh = CommandConversation {
        id: conversation,
        resumes: false,
    };
    assert_eq!(command.conversation.as_ref(), Some(&fresh));
    let waits = [
        rig.sessions.called("agent_ready"),
        rig.sessions.called("input_ready"),
    ];
    assert_eq!(
        waits.concat(),
        [format!("{session} 15000"), format!("{session} 20000")]
    );
    until(|| *rig.host.sheets.lock().unwrap() == [task.clone()]).await;
}

#[tokio::test]
async fn asks_an_agent_for_the_id_of_a_conversation_it_makes_itself() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    rig.designer.change(|facts| {
        facts.takes_ids = false;
        facts.makes_id = Some("made");
    });
    rig.start(&task).await.unwrap();
    let input = &rig.spawned()[0];
    assert_eq!(
        input.session_id_creation,
        Some(SessionIdCreationOutcome::Ok)
    );
    assert_eq!(input.agent_session_id, Some(Some("made".to_owned())));
}

#[tokio::test]
async fn tells_the_agent_its_job_once() {
    let rig = Rig::new();
    let (told, prompted) = (rig.databases.add_task(), rig.databases.add_task());
    let session = rig.start(&told).await.unwrap();
    assert_eq!(rig.commands()[0].system_prompt, None);
    assert_eq!(rig.briefs.brief(&session), DESIGN_AGENT_PROMPT);
    rig.agents.end_for(Some(PROJECT), &told).await.unwrap();
    assert_eq!(rig.briefs.brief(&session), DESIGN_AGENT_REMINDER);

    rig.designer
        .change(|facts| facts.takes_system_prompt = true);
    let session = rig.start(&prompted).await.unwrap();
    assert_eq!(rig.commands()[1].system_prompt, Some(DESIGN_AGENT_PROMPT));
    assert_eq!(rig.briefs.brief(&session), DESIGN_AGENT_REMINDER);
}

#[tokio::test]
async fn runs_as_the_settings_say_or_else_as_the_agent_draws_best() {
    let rig = Rig::new();
    rig.designer.change(|facts| {
        facts.model = Some("large");
        facts.effort = Some("high");
    });
    rig.choose(json!({ "agent": "claude" }));
    rig.start(&rig.databases.add_task()).await.unwrap();
    rig.choose(
        json!({ "agent": "claude", "permissionMode": "acceptEdits", "model": "small", "effort": "medium" }),
    );
    rig.start(&rig.databases.add_task()).await.unwrap();
    let commands = rig.commands().into_iter().map(|command| {
        let mode = command.permission_mode.as_str().to_owned();
        json!([
            mode,
            command.skips_bypass_warning,
            command.model,
            command.effort,
            command.cwd
        ])
    });
    let expected = [
        json!(["bypassPermissions", true, "large", "high", ROOT]),
        json!(["acceptEdits", false, "small", "medium", ROOT]),
    ];
    assert_eq!(commands.collect::<Vec<_>>(), expected);
}

fn used(cost: f64) -> SessionUsage {
    serde_json::from_value(json!({
        "contextWindow": {
            "usedPercentage": 30, "usedTokens": 300, "cacheTokens": 0,
            "totalInputTokens": 363_000, "totalOutputTokens": 1200, "contextWindowSize": 1_000_000,
        },
        "cost": { "totalCostUsd": cost, "totalDurationMs": 936_000 },
        "model": { "id": "model-id", "displayName": "Model" },
    }))
    .unwrap()
}

/// The effort and the cost of each session of a task.
fn spent(rig: &Rig, task: &str) -> Vec<(Option<String>, f64)> {
    let rows = rig.databases.connection(|connection| {
        DesignAgentUsageRepository::new(connection, &SystemStamps)
            .list_for_task(task)
            .unwrap()
    });
    rows.into_iter()
        .map(|row| (row.usage.effort, row.usage.cumulative_cost_usd.get()))
        .collect()
}

#[tokio::test]
async fn writes_what_a_session_used_as_it_ends() {
    let rig = Rig::new();
    let (task, silent) = (rig.databases.add_task(), rig.databases.add_task());
    rig.designer.change(|facts| facts.effort = Some("high"));
    let session = rig.start(&task).await.unwrap();
    rig.sessions
        .usage
        .lock()
        .unwrap()
        .insert(session.clone(), used(10.04));
    rig.agents.end_session(&session).await.unwrap();
    assert_eq!(spent(&rig, &task), [(Some("high".to_owned()), 10.04)]);

    let session = rig.start(&silent).await.unwrap();
    rig.agents.end_session(&session).await.unwrap();
    assert!(spent(&rig, &silent).is_empty() && rig.reports.stages().is_empty());
}

#[tokio::test]
async fn forgets_the_effort_of_a_removed_session() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    rig.designer.change(|facts| facts.effort = Some("high"));
    let id = rig.start(&task).await.unwrap();
    rig.sessions
        .usage
        .lock()
        .unwrap()
        .insert(id.clone(), used(1.0));
    let session = rig.sessions.rows.lock().unwrap()[&id].clone();
    // The row keeps an effort that was written, so nothing is written before the removal.
    rig.agents.session_removed(&id, Some(&session));
    rig.usage.capture_in_project(&session);
    assert_eq!(spent(&rig, &task), [(None, 1.0)]);
}

#[tokio::test]
async fn hands_out_the_agent_that_runs() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    // Both wait for the same start.
    let (first, second) = tokio::join!(rig.start(&task), rig.start(&task));
    let first = first.unwrap();
    assert_eq!(first, second.unwrap());
    assert_eq!(rig.start(&task).await.unwrap(), first);
    assert_eq!(rig.spawned_ids(), [first]);
}

#[tokio::test]
async fn starts_again_once_when_the_agent_left_its_shell() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    let first = rig.start(&task).await.unwrap();
    rig.sessions
        .change(&first, |session| session.has_user_input = Some(true));
    rig.keep(&task, json!({}));
    let left = first.clone();
    rig.sessions
        .agent_left
        .always(move |_, session| session == left);
    let (second, third) = tokio::join!(rig.start(&task), rig.start(&task));
    let second = second.unwrap();
    assert_eq!(second, third.unwrap());
    assert_eq!(rig.killed(), from_ref(&first));
    assert_eq!(rig.spawned_ids(), [first, second]);
    let resumed = &rig.spawned()[1];
    assert_eq!(resumed.resuming, Some(true));
    assert_eq!(
        resumed.agent_session_id,
        Some(Some("conversation-1".to_owned()))
    );
}

#[tokio::test]
async fn keeps_an_agent_that_waits_for_the_owner() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    rig.sessions.input_ready.always(|_, _| false);
    assert_eq!(rig.refusal(&task).await, WAITING);
    let session = rig.spawned_ids().remove(0);
    assert_eq!(rig.sessions.called("stalled"), [format!("{session} true")]);
    assert_eq!(rig.refusal(&task).await, WAITING);
    assert!(rig.killed().is_empty());
    let stalled = rig.sessions.called("stalled_at_start");
    assert_eq!(stalled, [format!("{session} false")]);

    rig.sessions.input_ready.always(|_, _| true);
    assert_eq!(rig.start(&task).await.unwrap(), session);
    assert_eq!(
        rig.sessions.called("stalled")[1],
        format!("{session} false")
    );
    assert_eq!(rig.spawned().len(), 1);
}

#[tokio::test]
async fn refuses_a_task_and_an_app_that_cannot_have_one() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    for (role, refusal) in [
        (
            "done",
            "The Design agent does not run in Done. Move the task out of Done first.",
        ),
        (
            "todo",
            "The Design agent does not run in To Do. Move the task out of To Do first.",
        ),
    ] {
        rig.move_to(&task, role);
        assert_eq!(rig.refusal(&task).await, refusal);
    }
    assert_eq!(rig.refusal("no-task").await, "That task is gone.");
    let task = rig.databases.add_task();
    rig.places.is_missing.store(true, Ordering::Relaxed);
    assert_eq!(
        rig.refusal(&task).await,
        "Kangentic cannot find Claude on this machine. Choose another Design agent in Settings, Artifacts."
    );
    rig.settings.config.lock().unwrap().mcp_server.enabled = false;
    assert_eq!(
        rig.refusal(&task).await,
        "The Design agent saves its pages through Kangentic's MCP server, which is off. Turn it on in Settings, MCP Server."
    );
    assert!(rig.spawned().is_empty());
    assert_eq!(rig.host.preflight_failures.lock().unwrap().len(), 5);
}

#[tokio::test]
async fn ends_a_session_whose_shell_did_not_start() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    *rig.sessions.spawn_status.lock().unwrap() = Some(SessionStatus::Exited);
    let refusal =
        "The Design agent's shell \"bash\" did not start. Check it in Settings, Terminal.";
    assert_eq!(rig.refusal(&task).await, refusal);
    assert_eq!(rig.sessions.called("remove"), rig.spawned_ids());
    assert!(rig.files.names_in(SESSIONS).is_err());
}

#[tokio::test]
async fn starts_a_new_conversation_when_the_agent_left_as_it_resumed() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    rig.keep(&task, json!({}));
    rig.designer.change(|facts| facts.tells_missing = false);
    rig.sessions
        .agent_left
        .always(|sessions, id| sessions.spawned.lock().unwrap()[0].id.as_deref() == Some(id));
    let session = rig.start(&task).await.unwrap();
    let spawned = rig.spawned_ids();
    assert_eq!((spawned.len(), &spawned[1]), (2, &session));
    let first = rig.spawned()[0].agent_session_id.clone().flatten();
    assert_eq!(first.as_deref(), Some("conversation-1"));
    assert_eq!(rig.killed(), [spawned[0].clone()]);
    assert_eq!(rig.kept(&task), None);
}

#[tokio::test]
async fn refuses_an_agent_that_ended_before_its_input_box() {
    // How the agent went, and whether the look for its input box said that it showed.
    let left_shell = |rig: &Rig| rig.sessions.agent_left.always(|_, _| true);
    let took_shell = |rig: &Rig| {
        rig.sessions.input_ready.always(|sessions, id| {
            sessions.change(id, |session| session.status = SessionStatus::Exited);
            false
        });
    };
    let went_during_the_look = |rig: &Rig| {
        rig.sessions.input_ready.always(|_, _| false);
        rig.sessions.agent_left.always(|sessions, id| {
            sessions.change(id, |session| session.status = SessionStatus::Exited);
            false
        });
    };
    let arrangements: [fn(&Rig); 3] = [left_shell, took_shell, went_during_the_look];
    for (index, arrange) in arrangements.into_iter().enumerate() {
        let rig = Rig::new();
        let task = rig.databases.add_task();
        arrange(&rig);
        assert_eq!(rig.refusal(&task).await, EXITED, "case {index}");
        // Nobody was unaware of it, and its row was still there.
        let told = format!("{} false true", rig.spawned_ids()[0]);
        assert_eq!(
            rig.sessions.called("exited_at_start"),
            [told],
            "case {index}"
        );
        assert!(rig.sessions.rows.lock().unwrap().is_empty(), "case {index}");
        assert!(rig.sessions.called("stalled").is_empty(), "case {index}");
    }
}

/// The line that starts the agent waits until the first look, and the shell runs it then.
fn run_line_in_look(rig: &Rig, is_gone_at_first: bool) {
    rig.sessions.is_line_pending.store(true, Ordering::Relaxed);
    let was_looked_at = AtomicBool::new(false);
    rig.sessions.agent_left.always(move |sessions, _| {
        sessions.is_line_pending.store(false, Ordering::Relaxed);
        !was_looked_at.swap(true, Ordering::Relaxed) && is_gone_at_first
    });
}

/// How often the agent's input box and its first drawing were waited for.
fn waits(rig: &Rig) -> (usize, usize) {
    let called = |name: &str| rig.sessions.called(name).len();
    (called("input_ready"), called("startup_drawn"))
}

/// A shell that is slow to run the line has no agent yet. It starts only then, so its input box is waited for again.
#[tokio::test]
async fn waits_for_a_slow_shell_to_start_the_agent() {
    let found_none = |rig: &Rig| run_line_in_look(rig, true);
    let found_one = |rig: &Rig| run_line_in_look(rig, false);
    let runs_after_the_look = |rig: &Rig| {
        rig.sessions.is_line_pending.store(true, Ordering::Relaxed);
        rig.sessions.agent_left.once(async { true });
    };
    let arrangements: [fn(&Rig); 3] = [found_none, found_one, runs_after_the_look];
    for (index, arrange) in arrangements.into_iter().enumerate() {
        let rig = Rig::new();
        let task = rig.databases.add_task();
        arrange(&rig);
        assert_eq!(
            rig.start(&task).await.unwrap(),
            rig.spawned_ids()[0],
            "case {index}"
        );
        assert_eq!(rig.spawned().len(), 1, "case {index}");
        assert!(rig.killed().is_empty(), "case {index}");
        assert_eq!(
            rig.sessions.called("late_line"),
            rig.spawned_ids(),
            "case {index}"
        );
        assert_eq!(waits(&rig), (2, 2), "case {index}");
    }
}

/// A shell whose clear nobody recognizes never shows the line, and its agent is there all the same.
#[tokio::test]
async fn hands_over_an_agent_that_is_there_though_its_line_never_showed() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    rig.sessions.is_line_pending.store(true, Ordering::Relaxed);
    assert_eq!(rig.start(&task).await.unwrap(), rig.spawned_ids()[0]);
    assert!(rig.sessions.called("late_line").is_empty());
    assert_eq!(waits(&rig), (1, 1));
}

#[tokio::test]
async fn keeps_a_conversation_whose_line_a_slow_shell_had_not_run() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    rig.keep(&task, json!({}));
    run_line_in_look(&rig, true);
    assert_eq!(rig.start(&task).await.unwrap(), rig.spawned_ids()[0]);
    assert_eq!(rig.spawned().len(), 1);
    let resumed = rig.spawned()[0].agent_session_id.clone().flatten();
    assert_eq!(resumed.as_deref(), Some("conversation-1"));
    assert!(rig.kept(&task).is_some());
}

#[tokio::test]
async fn an_agent_that_reaches_its_input_box_after_its_late_line_is_not_stalled() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    run_line_in_look(&rig, true);
    // Only the second whole wait says yes, and the last question, with no wait, says no again.
    rig.sessions.input_ready.once(async { false });
    rig.sessions.input_ready.once(async { true });
    rig.sessions.input_ready.always(|_, _| false);
    assert_eq!(rig.start(&task).await.unwrap(), rig.spawned_ids()[0]);
    assert!(rig.sessions.called("stalled").is_empty());
}

#[tokio::test]
async fn refuses_a_message_to_an_agent_whose_line_has_not_run() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    rig.start(&task).await.unwrap();
    run_line_in_look(&rig, true);
    assert_eq!(rig.refusal(&task).await, STARTING);
    assert!(rig.killed().is_empty());
    assert_eq!(rig.spawned().len(), 1);
}

#[tokio::test]
async fn refuses_an_agent_that_left_after_its_late_line_or_whose_line_never_ran() {
    for ran in [true, false] {
        let rig = Rig::new();
        let task = rig.databases.add_task();
        rig.sessions.is_line_pending.store(true, Ordering::Relaxed);
        rig.sessions.agent_left.always(|_, _| true);
        rig.sessions.late_line.always(move |_, _| ran);
        assert_eq!(rig.refusal(&task).await, EXITED, "{ran}");
        assert!(rig.sessions.rows.lock().unwrap().is_empty(), "{ran}");
        assert_eq!(
            rig.sessions.called("agent_left").len(),
            if ran { 2 } else { 1 }
        );
    }
}

/// The task that ends during that wait ends it.
#[tokio::test]
async fn the_end_of_a_task_ends_the_wait_for_a_slow_shell() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    run_line_in_look(&rig, true);
    let (_never, waits) = gate();
    rig.sessions.late_line.once(waits);
    let start = rig.begin(&task);
    until(|| !rig.sessions.called("late_line").is_empty()).await;
    rig.agents.end_for(Some(PROJECT), &task).await.unwrap();
    assert_eq!(refusal(start.await.unwrap()), MOVED_ON);
    assert_eq!(rig.killed(), rig.spawned_ids());
}

/// One that is replaced is not refused as still starting.
#[tokio::test]
async fn replaces_an_unused_agent_whose_line_has_not_run() {
    let rig = Rig::new();
    let (task, first) = warmed(&rig).await;
    rig.choose(json!({ "agent": "claude", "permissionMode": "acceptEdits" }));
    rig.sessions.is_line_pending.store(true, Ordering::Relaxed);
    let second = rig.start(&task).await.unwrap();
    assert_eq!(rig.killed(), from_ref(&first));
    assert_eq!(rig.spawned_ids(), [first, second]);
}

#[tokio::test]
async fn hands_over_an_agent_that_was_answered_during_the_look() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    rig.sessions
        .input_ready
        .always(|sessions, _| !sessions.called("agent_left").is_empty());
    assert_eq!(rig.start(&task).await.unwrap(), rig.spawned_ids()[0]);
    assert!(rig.sessions.called("stalled").is_empty());
}

#[tokio::test]
async fn hands_over_an_agent_once_its_first_screen_is_drawn() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    let (drawn, waits) = gate();
    rig.sessions.startup_drawn.once(waits);
    let start = rig.begin(&task);
    until(|| !rig.sessions.called("startup_drawn").is_empty()).await;
    settle().await;
    assert!(!start.is_finished());
    drawn.send(()).unwrap();
    assert_eq!(start.await.unwrap().unwrap(), rig.spawned_ids()[0]);
}

#[tokio::test]
async fn replaces_a_session_that_ended() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    rig.add_designer("stale", &task, |session| {
        session.status = SessionStatus::Exited
    });
    let session = rig.start(&task).await.unwrap();
    assert_eq!(rig.spawned_ids(), [session]);
    assert_eq!(rig.killed(), ["stale"]);
    assert_eq!(rig.sessions.called("remove"), ["stale"]);
}

#[tokio::test]
async fn undoes_what_a_failed_start_did() {
    let rig = Rig::new();
    let fails = |rig: &Rig| {
        let task = rig.databases.add_task();
        let start = rig.begin(&task);
        async move { start.await.unwrap().unwrap_err().to_string() }
    };
    rig.designer
        .change(|facts| facts.trust = Err("trust file is read-only"));
    assert_eq!(fails(&rig).await, "trust file is read-only");
    // There is no command yet to take back.
    assert!(rig.designer.released.lock().unwrap().is_empty());

    rig.designer.change(|facts| {
        facts.trust = Ok(());
        facts.session_env = Err("no room");
    });
    assert_eq!(fails(&rig).await, "no room");
    assert_eq!(rig.designer.released.lock().unwrap().len(), 1);

    rig.designer.change(|facts| facts.session_env = Ok(()));
    *rig.places.fetches.lock().unwrap() = Some(true);
    assert_eq!(fails(&rig).await, "the file changed on the host");
    assert_eq!(rig.designer.released.lock().unwrap().len(), 2);
    assert!(rig.places.abandoned.swap(false, Ordering::Relaxed));
    assert!(rig.spawned().is_empty());
    assert!(rig.files.names_in(SESSIONS).is_err());

    // Files that were written back belong to the session from its spawn on.
    *rig.places.fetches.lock().unwrap() = Some(false);
    rig.start(&rig.databases.add_task()).await.unwrap();
    assert!(!rig.places.abandoned.load(Ordering::Relaxed));
}

fn turn_writes(rig: &Rig, session: &str) -> Vec<String> {
    let turns = rig.host.turns.lock().unwrap();
    let of_session = turns.iter().filter(|turn| turn.session_id == session);
    of_session
        .map(|turn| turn.agent_session_id.clone())
        .collect()
}

#[tokio::test]
async fn writes_its_turns_with_no_task_at_each_end() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    let session = rig.start(&task).await.unwrap();
    rig.sessions.add("other", |_| ());
    let target: StoredCliTarget =
        serde_json::from_value(json!({ "kind": "wsl", "distro": "Ubuntu" })).unwrap();
    *rig.sessions.cli_target.lock().unwrap() = Some(target.clone());
    *rig.host.transcript_path.lock().unwrap() = Some("/home/dev/transcript.jsonl".to_owned());
    rig.sessions.change(&session, |session| {
        session.agent_session_id = Some("conversation".to_owned());
    });
    rig.agents.transient_turn_ended("other");
    rig.agents.transient_turn_ended("gone");
    rig.agents.transient_turn_ended(&session);
    let written = |count| rig.host.turns.lock().unwrap().len() == count;
    until(|| written(1)).await;
    settle().await;
    let turn = TurnWrite {
        project_id: PROJECT.to_owned(),
        session_id: session.clone(),
        agent_session_id: "conversation".to_owned(),
        session_type: "claude_agent".to_owned(),
        cwd: ROOT.to_owned(),
        cli_target: Some(target),
        transcript_path: Some("/home/dev/transcript.jsonl".to_owned()),
    };
    assert_eq!(*rig.host.turns.lock().unwrap(), from_ref(&turn));
    rig.agents.end_session(&session).await.unwrap();
    // The end of the session does not wait for the write.
    until(|| written(2)).await;
    assert_eq!(*rig.host.turns.lock().unwrap(), [turn.clone(), turn]);
}

#[tokio::test]
async fn writes_no_turn_it_knows_too_little_of() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    let session = rig.start(&task).await.unwrap();
    let ends = || rig.agents.transient_turn_ended(&session);
    rig.designer.change(|facts| facts.session_type = "");
    ends();
    rig.designer
        .change(|facts| facts.session_type = "claude_agent");
    let name = rig
        .sessions
        .agents
        .lock()
        .unwrap()
        .remove(&session)
        .unwrap();
    ends();
    rig.sessions
        .agents
        .lock()
        .unwrap()
        .insert(session.clone(), name);
    rig.sessions
        .change(&session, |session| session.agent_session_id = None);
    ends();
    rig.sessions.change(&session, |session| {
        session.agent_session_id = Some("conversation".to_owned());
        session.cwd = String::new();
    });
    ends();
    settle().await;
    assert!(rig.host.turns.lock().unwrap().is_empty());
    rig.sessions
        .change(&session, |session| session.cwd = ROOT.to_owned());
    ends();
    settle().await;
    assert_eq!(turn_writes(&rig, &session), ["conversation"]);
}

#[tokio::test]
async fn writes_the_last_of_the_turns_that_ended_during_a_write() {
    let rig = Rig::new();
    let (task, other) = (rig.databases.add_task(), rig.databases.add_task());
    let session = rig.start(&task).await.unwrap();
    let other = rig.start(&other).await.unwrap();
    let ends_in = |conversation: &str| {
        rig.sessions.change(&session, |session| {
            session.agent_session_id = Some(conversation.to_owned());
        });
        rig.agents.transient_turn_ended(&session);
    };
    let (written, waits) = gate::<bool>();
    let first = Box::pin(async move {
        waits.await;
        Err(Caught::named("Error", "worker down").into())
    });
    rig.host.turn_answers.lock().unwrap().push(first);
    ends_in("first");
    settle().await;
    ends_in("second");
    ends_in("third");
    rig.agents.transient_turn_ended(&other);
    settle().await;
    assert_eq!(turn_writes(&rig, &session), ["first"]);
    assert_eq!(turn_writes(&rig, &other).len(), 1);
    // A write that fails is reported, and the next one still comes.
    written.send(true).unwrap();
    settle().await;
    assert_eq!(turn_writes(&rig, &session), ["first", "third"]);
    assert_eq!(rig.reports.stages(), ["turn_index"]);
    ends_in("fourth");
    settle().await;
    assert_eq!(turn_writes(&rig, &session), ["first", "third", "fourth"]);
}

#[tokio::test]
async fn closes_the_page_when_a_turn_or_the_agent_ends() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    let session = rig.start(&task).await.unwrap();
    rig.sessions
        .add("own", |session| session.task_id = task.clone());
    let closed = || std::mem::take(&mut *rig.host.closed_pages.lock().unwrap());
    rig.agents
        .activity_changed(&session, ActivityState::Thinking);
    rig.agents
        .activity_changed(&session, ActivityState::Permission);
    rig.agents.activity_changed("own", ActivityState::Idle);
    assert!(closed().is_empty());
    rig.agents.activity_changed(&session, ActivityState::Idle);
    assert_eq!(closed(), from_ref(&task));

    // Another one of the task may use the page.
    rig.add_designer("old", &task, |_| ());
    rig.agents.exited("old");
    assert!(closed().is_empty());
    rig.sessions
        .change("old", |session| session.status = SessionStatus::Exited);
    rig.agents.exited(&session);
    assert_eq!(closed(), from_ref(&task));

    let row = rig.sessions.rows.lock().unwrap().shift_remove(&session);
    rig.agents.session_removed(&session, row.as_ref());
    rig.agents.session_removed("gone", None);
    assert_eq!(closed(), [task]);
}

#[tokio::test]
async fn reports_a_page_that_does_not_close() {
    let rig = Rig::new();
    let session = rig.start(&rig.databases.add_task()).await.unwrap();
    rig.host.fails_to_close.store(true, Ordering::Relaxed);
    rig.agents.activity_changed(&session, ActivityState::Idle);
    rig.agents.exited(&session);
    assert_eq!(
        rig.reports.stages(),
        ["browser_turn_end", "browser_agent_end"]
    );
    let reported = rig.reports.errors.lock().unwrap();
    let is_warning = |(_, details): &(Caught, ReportDetails)| details.level == ReportLevel::Warning;
    assert!(reported.iter().all(is_warning));
}

/// Opens the view of a new task, and waits for its agent.
async fn warmed(rig: &Rig) -> (String, String) {
    let task = rig.databases.add_task();
    rig.agents.warm(PROJECT, &task).unwrap();
    until(|| rig.agents.is_up(&task)).await;
    let session = rig.agents.live_session(&task).unwrap();
    (task, session)
}

#[tokio::test]
async fn a_view_starts_nothing_for_a_task_that_cannot_have_one() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    let starts = || {
        rig.agents.warm(PROJECT, &task).unwrap();
        rig.agents.is_starting(&task)
    };
    for role in ["todo", "done"] {
        rig.move_to(&task, role);
        assert!(!starts());
    }
    let task = rig.databases.add_task();
    let starts = || {
        rig.agents.warm(PROJECT, &task).unwrap();
        rig.agents.is_starting(&task)
    };
    rig.choose_none();
    assert!(!starts());
    rig.choose(json!({ "agent": "claude" }));
    rig.host.is_memory_low.store(true, Ordering::Relaxed);
    assert!(!starts());
    rig.host.is_memory_low.store(false, Ordering::Relaxed);
    rig.host.awaits_worktree.store(true, Ordering::Relaxed);
    assert!(!starts());
    let worktree = format!("{ROOT}/.kangentic/worktrees/1");
    rig.put_in_worktree(&task, &worktree);
    assert!(starts());
    until(|| rig.agents.is_up(&task)).await;
    assert_eq!(rig.spawned()[0].cwd, worktree);
}

#[tokio::test]
async fn a_view_on_a_host_waits_for_the_worktree_the_task_is_to_get() {
    let remote = ProjectRemote {
        host_id: "host-a".to_owned(),
        path: "/srv/app".to_owned(),
    };
    let rig = Rig::of_project_on(Some(remote));
    let task = rig.databases.add_task();
    rig.agents.warm(PROJECT, &task).unwrap();
    assert!(!rig.agents.is_starting(&task));
    rig.settings.config.lock().unwrap().git.worktrees_enabled = false;
    rig.agents.warm(PROJECT, &task).unwrap();
    assert!(rig.agents.is_starting(&task));
}

#[tokio::test]
async fn a_message_joins_the_start_of_a_view() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    rig.agents.warm(PROJECT, &task).unwrap();
    let joined = rig.start(&task).await.unwrap();
    rig.agents.warm(PROJECT, &task).unwrap();
    assert_eq!(rig.start(&task).await.unwrap(), joined);
    assert_eq!(rig.spawned_ids(), [joined]);
}

#[tokio::test]
async fn ends_an_agent_nobody_used_at_the_second_check_that_agrees() {
    let lines = Lines::default();
    let _logged = lines.listen();
    type Arrange = fn(&Rig, &str);
    let open = |rig: &Rig| rig.sessions.is_open.store(true, Ordering::Relaxed);
    let is_open: Arrange = |rig, _| rig.sessions.is_open.store(true, Ordering::Relaxed);
    let is_unset: Arrange = |rig, _| rig.choose_none();
    let cases: [(Arrange, bool, Option<&str>); 4] = [
        (|_, _| (), false, Some("task closed")),
        (is_open, false, None),
        (is_unset, true, Some("choice changed")),
        (|rig, session| rig.message(session), false, None),
    ];
    for (index, (arrange, opens, reason)) in cases.into_iter().enumerate() {
        let rig = Rig::new();
        let (task, session) = warmed(&rig).await;
        arrange(&rig, &session);
        if opens {
            open(&rig);
        }
        rig.agents.end_closed();
        assert!(rig.killed().is_empty(), "case {index}");
        rig.agents.end_closed();
        assert_eq!(
            rig.killed().len(),
            usize::from(reason.is_some()),
            "case {index}"
        );
        let expected = reason.map(|reason| {
            let (task, session) = (&task[..8], &session[..8]);
            format!("[DESIGN-AGENT] ended unused: {reason} (task {task}, session {session})")
        });
        assert_eq!(
            lines.take("ended unused"),
            Vec::from_iter(expected),
            "case {index}"
        );
    }
}

#[tokio::test]
async fn counts_only_checks_in_a_row() {
    let rig = Rig::new();
    warmed(&rig).await;
    for is_open in [false, true, false] {
        rig.sessions.is_open.store(is_open, Ordering::Relaxed);
        rig.agents.end_closed();
    }
    assert!(rig.killed().is_empty());
    rig.agents.end_closed();
    assert_eq!(rig.killed().len(), 1);
}

#[tokio::test]
async fn a_new_start_for_a_view_has_no_strike_of_the_one_before() {
    let rig = Rig::new();
    let (task, first) = warmed(&rig).await;
    rig.agents.end_closed();
    rig.choose(json!({ "agent": "codex", "permissionMode": null }));
    rig.agents.warm(PROJECT, &task).unwrap();
    until(|| rig.agents.is_up(&task)).await;
    assert_eq!(rig.killed(), from_ref(&first));
    rig.agents.end_closed();
    assert_eq!(rig.killed(), [first]);
    rig.agents.end_closed();
    assert_eq!(rig.killed().len(), 2);
}

#[tokio::test]
async fn says_whether_anybody_watched_an_agent_exit() {
    let rig = Rig::new();
    rig.sessions.agent_left.always(|_, _| true);
    let (unwatched, joined) = (rig.databases.add_task(), rig.databases.add_task());
    rig.agents.warm(PROJECT, &unwatched).unwrap();
    until(|| !rig.agents.is_starting(&unwatched)).await;
    rig.agents.warm(PROJECT, &joined).unwrap();
    assert_eq!(rig.refusal(&joined).await, EXITED);
    let spawned = rig.spawned_ids();
    let told = [
        format!("{} true true", spawned[0]),
        format!("{} false true", spawned[1]),
    ];
    assert_eq!(rig.sessions.called("exited_at_start"), told);
}

#[tokio::test]
async fn leaves_an_agent_whose_first_message_is_on_its_way() {
    let rig = Rig::new();
    let (task, _) = warmed(&rig).await;
    rig.start(&task).await.unwrap();
    rig.agents.end_closed();
    rig.agents.end_closed();
    assert!(rig.killed().is_empty());
}

#[tokio::test]
async fn a_view_starts_the_agent_chosen_since_unless_it_was_messaged() {
    let rig = Rig::new();
    let (task, first) = warmed(&rig).await;
    rig.choose(json!({ "agent": "claude", "permissionMode": "acceptEdits" }));
    rig.agents.warm(PROJECT, &task).unwrap();
    until(|| rig.agents.is_up(&task)).await;
    assert_eq!(rig.killed(), [first]);
    let mode = rig.spawned()[1].permission_mode.clone().flatten().unwrap();
    assert_eq!(mode.as_str(), "acceptEdits");
    let second = rig.start(&task).await.unwrap();
    rig.message(&second);
    rig.choose(json!({ "agent": "claude", "permissionMode": null }));
    rig.agents.warm(PROJECT, &task).unwrap();
    assert_eq!(rig.start(&task).await.unwrap(), second);
}

#[tokio::test(start_paused = true)]
async fn looks_every_minute_until_no_agent_is_left() {
    let rig = Rig::new();
    let minute = || tokio::time::sleep(CLOSED_CHECK);
    warmed(&rig).await;
    minute().await;
    assert!(rig.killed().is_empty());
    minute().await;
    assert_eq!(rig.killed().len(), 1);
    // The check after the last end is the last one, and the next start brings it back.
    minute().await;
    rig.sessions.calls.lock().unwrap().clear();
    minute().await;
    minute().await;
    assert!(rig.sessions.called("list").is_empty());
    assert!(rig.sessions.calls.lock().unwrap().is_empty());
    warmed(&rig).await;
    minute().await;
    minute().await;
    assert_eq!(rig.killed().len(), 1);
}

#[tokio::test]
async fn serves_the_build_while_an_agent_of_the_task_runs() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    let (ensured, stopped) = (format!("ensure {PROJECT} {task}"), format!("stop {task}"));
    let session = rig.start(&task).await.unwrap();
    assert_eq!(rig.builds.take(), from_ref(&ensured));
    rig.start(&task).await.unwrap();
    assert_eq!(rig.builds.take(), [ensured]);
    rig.add_designer("old", &task, |_| ());
    rig.agents.end_session("old").await.unwrap();
    assert!(rig.builds.take().is_empty());
    rig.agents.end_session(&session).await.unwrap();
    assert_eq!(rig.builds.take(), from_ref(&stopped));
    rig.agents.end_for(Some(PROJECT), &task).await.unwrap();
    assert_eq!(rig.builds.take(), [stopped]);
}

#[tokio::test]
async fn the_end_of_a_task_ends_its_agent_and_then_its_folder() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    let session = rig.start(&task).await.unwrap();
    let folder = format!("{SESSIONS}/{session}");
    assert!(rig.files.exists(&folder));
    let (exit, waits) = gate();
    rig.sessions.exits.once(waits);
    let ended = rig.agents.end_for(Some(PROJECT), &task);
    until(|| !rig.sessions.called("remove").is_empty()).await;
    settle().await;
    assert!(rig.files.exists(&folder));
    exit.send(()).unwrap();
    ended.await.unwrap();
    assert!(!rig.files.exists(&folder));
    let calls = rig.sessions.calls.lock().unwrap().join("\n");
    assert!(calls.contains(&format!(
        "kill {session}\nawait_exit {session}\nremove {session}"
    )));
}

#[tokio::test]
async fn the_end_of_a_task_with_no_agent_reads_no_sessions() {
    let rig = Rig::new();
    rig.agents.end_for(Some(PROJECT), "never").await.unwrap();
    assert!(rig.sessions.calls.lock().unwrap().is_empty());
    assert_eq!(rig.builds.take(), ["stop never"]);
}

#[tokio::test]
async fn the_end_of_a_task_calls_off_a_start() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    let (_never, waits) = gate();
    rig.sessions.input_ready.once(waits);
    let start = rig.begin(&task);
    until(|| !rig.sessions.called("input_ready").is_empty()).await;
    rig.agents.end_for(Some(PROJECT), &task).await.unwrap();
    assert_eq!(refusal(start.await.unwrap()), MOVED_ON);
    let spawned = rig.spawned_ids();
    assert_eq!(rig.killed(), spawned);
    assert_eq!(rig.sessions.called("remove"), spawned);
    // It did not exit as it started. It was ended.
    assert!(rig.sessions.called("exited_at_start").is_empty());
    assert_eq!(*rig.host.preflight_failures.lock().unwrap(), [MOVED_ON]);
}

#[tokio::test]
async fn nothing_starts_while_the_task_ends() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    rig.start(&task).await.unwrap();
    let (exit, waits) = gate();
    rig.sessions.exits.once(waits);
    let ended = rig.agents.end_for(Some(PROJECT), &task);
    assert_eq!(rig.refusal(&task).await, MOVED_ON);
    until(|| !rig.sessions.called("await_exit").is_empty()).await;
    assert_eq!(rig.refusal(&task).await, MOVED_ON);
    rig.agents.warm(PROJECT, &task).unwrap();
    exit.send(()).unwrap();
    ended.await.unwrap();
    assert_eq!(rig.spawned().len(), 1);
    assert!(rig.sessions.rows.lock().unwrap().is_empty());
    let session = rig.start(&task).await.unwrap();
    assert_eq!(rig.spawned_ids()[1], session);
}

#[tokio::test]
async fn hands_out_no_agent_when_the_task_ends_during_the_look() {
    for (has_left, is_line_pending) in [(false, false), (true, false), (true, true)] {
        let rig = Rig::new();
        let task = rig.databases.add_task();
        rig.start(&task).await.unwrap();
        rig.sessions.calls.lock().unwrap().clear();
        let line = &rig.sessions.is_line_pending;
        line.store(is_line_pending, Ordering::Relaxed);
        let (answer, waits) = gate();
        rig.sessions.agent_left.once(waits);
        let send = rig.begin(&task);
        until(|| !rig.sessions.called("agent_left").is_empty()).await;
        let (exit, exits) = gate();
        rig.sessions.exits.once(exits);
        let ended = rig.agents.end_for(Some(PROJECT), &task);
        answer.send(has_left).unwrap();
        assert_eq!(refusal(send.await.unwrap()), MOVED_ON);
        exit.send(()).unwrap();
        ended.await.unwrap();
        assert_eq!(rig.spawned().len(), 1);
    }
}

#[tokio::test]
async fn is_up_from_the_end_of_its_start() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    let states = || {
        let agents = &rig.agents;
        (agents.is_starting(&task), agents.is_up(&task))
    };
    assert_eq!(states(), (false, false));
    let (ready, waits) = gate();
    rig.sessions.input_ready.once(waits);
    let start = rig.begin(&task);
    until(|| !rig.sessions.called("input_ready").is_empty()).await;
    assert_eq!(states(), (true, false));
    assert!(!rig.agents.is_starting("other"));
    ready.send(true).unwrap();
    let session = start.await.unwrap().unwrap();
    assert_eq!(states(), (false, true));
    assert_eq!(rig.agents.live_session(&task), Some(session.clone()));
    assert_eq!(rig.agents.live_session("other"), None);
    rig.sessions
        .change(&session, |session| session.status = SessionStatus::Exited);
    assert_eq!(rig.agents.live_session(&task), None);
    rig.agents.end_for(Some(PROJECT), &task).await.unwrap();
    assert_eq!(states(), (false, false));
}

#[tokio::test]
async fn a_project_that_closes_ends_only_its_own_agents() {
    let rig = Rig::new();
    let (one, two) = (rig.databases.add_task(), rig.databases.add_task());
    let first = rig.start(&one).await.unwrap();
    let second = rig.start_in("project-2", &two).await.unwrap();
    rig.builds.take();
    rig.agents.end_of_project(PROJECT).await.unwrap();
    assert_eq!(rig.killed(), [first]);
    assert_eq!(rig.agents.live_session(&two), Some(second));
    assert!(rig.builds.take().contains(&format!("stop of {PROJECT}")));
    rig.agents.end_of_project("project-3").await.unwrap();
    assert_eq!(rig.builds.take(), ["stop of project-3"]);
}

#[tokio::test]
async fn keeps_the_conversation_from_the_first_message_on() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    let session = rig.start(&task).await.unwrap();
    rig.agents.session_changed(&session);
    assert_eq!(rig.kept(&task), None);
    rig.message(&session);
    let minted = rig.spawned()[0].agent_session_id.clone().flatten().unwrap();
    let kept = json!({
        "agentName": "claude", "agentSessionId": minted, "sessionId": session, "cwd": ROOT,
        "cliTarget": null, "accountId": null, "lastTurnMs": null,
    });
    assert_eq!(rig.kept(&task), Some(kept));
    // The same text is not written twice.
    rig.keep_text(&task, None);
    rig.agents.session_changed(&session);
    assert_eq!(rig.kept(&task), None);
    rig.sessions.change(&session, |session| {
        session.agent_session_id = Some("moved".to_owned());
    });
    rig.agents.session_changed(&session);
    assert_eq!(rig.kept(&task).unwrap()["agentSessionId"], "moved");
}

#[tokio::test]
async fn keeps_the_conversation_of_an_agent_that_was_typed_to_as_it_waited() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    rig.sessions.input_ready.once(async { false });
    rig.sessions.input_ready.once(async { false });
    assert_eq!(rig.refusal(&task).await, WAITING);
    rig.message(&rig.spawned_ids()[0]);
    assert_eq!(rig.kept(&task), None);
    rig.start(&task).await.unwrap();
    assert!(rig.kept(&task).is_some());
}

#[tokio::test]
async fn goes_on_in_the_conversation() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    rig.keep(&task, json!({ "lastTurnMs": 48_000 }));
    let session = rig.start(&task).await.unwrap();
    let conversation = CommandConversation {
        id: "conversation-1".to_owned(),
        resumes: true,
    };
    assert_eq!(rig.commands()[0].conversation, Some(conversation));
    let input = serde_json::to_value(&rig.spawned()[0]).unwrap();
    assert_eq!(input["agentSessionId"], "conversation-1");
    assert_eq!(
        (&input["resuming"], &input["hasUserInput"]),
        (&json!(true), &json!(true))
    );
    assert_eq!(input["designAgentLastTurnMs"], 48_000);
    assert_eq!(input["sessionIdCreation"], "not_asked");
    let account = json!(["claude", "account-1", ["conversation-1", ROOT]]);
    assert_eq!(*rig.host.accounts_asked.lock().unwrap(), [account]);
    assert_eq!(
        rig.sessions.called("idle_authoritative"),
        from_ref(&session)
    );
    assert_eq!(rig.briefs.brief(&session), DESIGN_AGENT_REMINDER);
    assert_eq!(rig.kept(&task).unwrap()["lastTurnMs"], 48_000);
    rig.sessions.change(&session, |session| {
        session.design_agent_last_turn_ms = Some(3_000.into());
    });
    rig.agents.session_changed(&session);
    assert_eq!(rig.kept(&task).unwrap()["lastTurnMs"], 3_000);
}

#[tokio::test]
async fn starts_a_new_conversation_when_it_cannot_go_on() {
    type Arrange = fn(&Rig, &str);
    let cases: [(&str, Arrange); 4] = [
        ("another agent is set", |rig, task| {
            rig.keep(task, json!({ "agentName": "codex", "lastTurnMs": 48_000 }));
        }),
        ("it ran somewhere else", |rig, task| {
            rig.keep(
                task,
                json!({ "cliTarget": r#"{"kind":"wsl","distro":"Ubuntu"}"# }),
            );
        }),
        ("its history is gone", |rig, task| {
            rig.keep(task, json!({}));
            rig.designer.change(|facts| facts.history = Ok(None));
        }),
        ("the record is damaged", |rig, task| {
            rig.keep_text(task, Some("{ not json"));
        }),
    ];
    for (reason, arrange) in cases {
        let rig = Rig::new();
        let task = rig.databases.add_task();
        arrange(&rig, &task);
        rig.start(&task).await.unwrap();
        assert!(
            !rig.commands()[0].conversation.as_ref().unwrap().resumes,
            "{reason}"
        );
        let input = serde_json::to_value(&rig.spawned()[0]).unwrap();
        for member in ["resuming", "hasUserInput", "designAgentLastTurnMs"] {
            assert_eq!(input.get(member), None::<&Value>, "{reason}: {member}");
        }
        assert!(
            rig.sessions.called("idle_authoritative").is_empty(),
            "{reason}"
        );
    }
}

#[tokio::test]
async fn goes_on_when_the_history_cannot_be_looked_up() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    rig.keep(&task, json!({}));
    rig.designer.change(|facts| facts.history = Err("EACCES"));
    rig.start(&task).await.unwrap();
    assert!(rig.commands()[0].conversation.as_ref().unwrap().resumes);
    assert_eq!(rig.reports.stages(), ["history_locate"]);
}

#[tokio::test]
async fn drops_a_conversation_the_agent_does_not_have() {
    let says_so = |rig: &Rig| {
        let refusal = "No conversation found with session ID: conversation-1";
        *rig.sessions.scrollback.lock().unwrap() = Some(refusal.to_owned());
    };
    let exits = |rig: &Rig| {
        rig.sessions.agent_ready.always(|sessions, id| {
            if sessions.spawned.lock().unwrap().len() == 1 {
                sessions.change(id, |session| session.status = SessionStatus::Exited);
            }
            true
        });
    };
    let arrangements: [fn(&Rig); 2] = [says_so, exits];
    for (arrange, cause) in arrangements.into_iter().zip(["no_conversation", "exited"]) {
        let rig = Rig::new();
        let task = rig.databases.add_task();
        rig.keep(&task, json!({}));
        arrange(&rig);
        let session = rig.start(&task).await.unwrap();
        let resumes = rig
            .commands()
            .into_iter()
            .map(|command| command.conversation.unwrap().resumes);
        assert_eq!(resumes.collect::<Vec<_>>(), [true, false], "{cause}");
        let spawned = rig.spawned_ids();
        assert_eq!(spawned[1], session, "{cause}");
        assert_eq!(rig.killed(), [spawned[0].clone()], "{cause}");
        assert_eq!(rig.kept(&task), None, "{cause}");
        let tags = json!({ "agent": "claude", "resume_cause": cause, "cli_place": "local" });
        let messages = rig.reports.take_messages();
        assert_eq!((messages.len(), &messages[0][1]), (1, &tags));
    }
}

#[tokio::test]
async fn keeps_the_conversation_of_an_agent_that_waits_for_the_owner() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    rig.keep(&task, json!({}));
    rig.sessions.input_ready.always(|_, _| false);
    assert_eq!(rig.refusal(&task).await, WAITING);
    assert_eq!((rig.spawned().len(), rig.killed().len()), (1, 0));
    assert!(rig.kept(&task).is_some());
}

/// What keeps a messaged agent up while its task is closed.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Holds {
    Nothing,
    OpenTask,
    Work,
    Permission,
    Draft,
    BackgroundJob,
}

/// A messaged agent that rests, but for what holds it.
async fn resting(holds: Holds) -> (Rig, String, String) {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    let session = rig.start(&task).await.unwrap();
    rig.message(&session);
    let activity = match holds {
        Holds::Work => ActivityState::Thinking,
        Holds::Permission => ActivityState::Permission,
        _ => ActivityState::Idle,
    };
    rig.sessions
        .activities
        .lock()
        .unwrap()
        .insert(session.clone(), activity);
    rig.sessions
        .is_open
        .store(holds == Holds::OpenTask, Ordering::Relaxed);
    rig.sessions
        .runs_in_background
        .store(holds == Holds::BackgroundJob, Ordering::Relaxed);
    let draft = if holds == Holds::Draft {
        "make it"
    } else {
        " \n"
    };
    *rig.sessions.draft.lock().unwrap() = Some(draft.to_owned());
    (rig, task, session)
}

#[tokio::test]
async fn ends_an_agent_that_rests_while_its_task_is_closed() {
    let lines = Lines::default();
    let _logged = lines.listen();
    for holds in [
        Holds::Nothing,
        Holds::OpenTask,
        Holds::Work,
        Holds::Permission,
        Holds::Draft,
        Holds::BackgroundJob,
    ] {
        let (rig, task, session) = resting(holds).await;
        let ends = holds == Holds::Nothing;
        rig.agents.end_closed();
        assert_eq!(rig.killed().len(), usize::from(ends), "check, {holds:?}");
        assert!(rig.kept(&task).is_some());
        let logged = lines.take("ended after its turn: task closed");
        assert_eq!(logged.len(), usize::from(ends), "check, {holds:?}");
        drop((rig, session));

        // An idle pause also ends one that asks for a permission.
        let (rig, task, session) = resting(holds).await;
        let ends = ends || holds == Holds::Permission;
        rig.agents.idle_timeout(&session);
        assert_eq!(rig.killed().len(), usize::from(ends), "pause, {holds:?}");
        assert!(rig.kept(&task).is_some());
        let logged = lines.take("ended idle: idle timeout");
        assert_eq!(logged.len(), usize::from(ends), "pause, {holds:?}");
    }
}

#[tokio::test]
async fn keeps_an_agent_whose_conversation_could_not_be_kept() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    // It names no conversation.
    rig.designer.change(|facts| facts.takes_ids = false);
    let session = rig.start(&task).await.unwrap();
    rig.message(&session);
    let idle = ActivityState::Idle;
    rig.sessions
        .activities
        .lock()
        .unwrap()
        .insert(session.clone(), idle);
    rig.agents.end_closed();
    assert_eq!((rig.kept(&task), rig.killed().len()), (None, 0));
}

#[tokio::test]
async fn goes_on_only_once_the_agent_before_has_exited() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    let first = rig.start(&task).await.unwrap();
    let (exit, waits) = gate();
    rig.sessions.exits.once(waits);
    let ended = rig.agents.end_session(&first);
    let second = rig.begin(&task);
    settle().await;
    tokio::time::sleep(Duration::from_millis(5)).await;
    assert_eq!(rig.spawned().len(), 1);
    exit.send(()).unwrap();
    ended.await.unwrap();
    second.await.unwrap().unwrap();
    assert_eq!(rig.spawned().len(), 2);
}

#[tokio::test]
async fn ends_what_a_quit_left_on_a_host_before_it_goes_on() {
    let remote = ProjectRemote {
        host_id: "host-a".to_owned(),
        path: "/srv/app".to_owned(),
    };
    let rig = Rig::of_project_on(Some(remote));
    let task = rig.databases.add_task();
    rig.keep(&task, json!({}));
    rig.start(&task).await.unwrap();
    let ended = format!("host-a {PROJECT} session-1");
    assert_eq!(*rig.places.ended_on_hosts.lock().unwrap(), [ended]);
    assert!(rig.places.questions.lock().unwrap()[0].requires_remote);
}

#[tokio::test]
async fn forgets_the_conversation_only_as_the_task_ends() {
    let rig = Rig::new();
    let (task, earlier) = (rig.databases.add_task(), rig.databases.add_task());
    rig.keep(&earlier, json!({}));
    // The kill itself changes the session, which must not bring the conversation back.
    let agents = Arc::downgrade(&rig.agents);
    let changes = move |session: &str| {
        if let Some(agents) = agents.upgrade() {
            agents.session_changed(session);
        }
    };
    *rig.sessions.on_kill.lock().unwrap() = Some(Arc::new(changes));
    let session = rig.start(&task).await.unwrap();
    rig.message(&session);
    rig.agents.end_of_project(PROJECT).await.unwrap();
    assert!(rig.kept(&task).is_some());
    let session = rig.start(&task).await.unwrap();
    rig.message(&session);
    rig.agents.end_for(Some(PROJECT), &task).await.unwrap();
    rig.agents.end_for(Some(PROJECT), &earlier).await.unwrap();
    assert_eq!((rig.kept(&task), rig.kept(&earlier)), (None, None));
}

#[tokio::test]
async fn an_end_has_ended_the_session_when_the_call_returns() {
    for ends_project in [false, true] {
        let rig = Rig::new();
        let task = rig.databases.add_task();
        let session = rig.start(&task).await.unwrap();
        let (exit, waits) = gate();
        rig.sessions.exits.once(waits);
        let ended = if ends_project {
            rig.agents.end_of_project(PROJECT)
        } else {
            rig.agents.end_for(Some(PROJECT), &task)
        };
        assert_eq!(rig.killed(), from_ref(&session));
        assert_eq!(rig.sessions.called("remove"), [session]);
        assert_eq!(rig.agents.live_session(&task), None);
        exit.send(()).unwrap();
        ended.await.unwrap();
    }
}

#[tokio::test]
async fn a_session_that_is_ending_is_not_ended_again() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    let session = rig.start(&task).await.unwrap();
    // Another thread can ask for the same end before the session is out of the list.
    let (agents, asks) = (Arc::downgrade(&rig.agents), AtomicBool::new(true));
    let ends_again = move |session: &str| {
        if let Some(agents) = agents
            .upgrade()
            .filter(|_| asks.swap(false, Ordering::Relaxed))
        {
            drop(agents.end_session(session));
        }
    };
    *rig.sessions.on_kill.lock().unwrap() = Some(Arc::new(ends_again));
    rig.agents.end_session(&session).await.unwrap();
    assert_eq!(rig.killed(), from_ref(&session));
    assert_eq!(rig.sessions.called("remove"), [session]);
}

#[tokio::test]
async fn the_end_of_a_task_of_no_project_keeps_the_conversation() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    let session = rig.start(&task).await.unwrap();
    rig.message(&session);
    rig.agents.end_for(None, &task).await.unwrap();
    assert_eq!(rig.killed(), [session]);
    assert!(rig.kept(&task).is_some());
}

#[tokio::test]
async fn a_message_starts_the_agent_chosen_since_unless_it_was_messaged() {
    for is_messaged in [false, true] {
        let rig = Rig::new();
        let (task, first) = warmed(&rig).await;
        if is_messaged {
            rig.message(&first);
        }
        rig.choose(json!({ "agent": "claude", "permissionMode": "acceptEdits" }));
        let second = rig.start(&task).await.unwrap();
        assert_eq!(second == first, is_messaged);
        assert_eq!(rig.killed().len(), usize::from(!is_messaged));
    }
}

#[tokio::test]
async fn a_view_leaves_an_agent_that_was_messaged_or_that_no_view_started() {
    let rig = Rig::new();
    let (viewed, messaged) = warmed(&rig).await;
    rig.message(&messaged);
    let sent_to = rig.databases.add_task();
    let sent = rig.start(&sent_to).await.unwrap();
    rig.choose(json!({ "agent": "claude", "permissionMode": "acceptEdits" }));
    for task in [&viewed, &sent_to] {
        rig.agents.warm(PROJECT, task).unwrap();
        assert!(!rig.agents.is_starting(task));
    }
    assert!(rig.killed().is_empty());
    assert_eq!(rig.spawned_ids(), [messaged, sent]);
}

#[tokio::test]
async fn a_check_during_the_start_for_a_view_counts_for_nothing() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    let (ready, waits) = gate();
    rig.sessions.input_ready.once(waits);
    rig.agents.warm(PROJECT, &task).unwrap();
    until(|| !rig.sessions.called("input_ready").is_empty()).await;
    rig.agents.end_closed();
    rig.agents.end_closed();
    ready.send(true).unwrap();
    until(|| rig.agents.is_up(&task)).await;
    rig.agents.end_closed();
    assert!(rig.killed().is_empty());
    rig.agents.end_closed();
    assert_eq!(rig.killed(), rig.spawned_ids());
}

#[tokio::test]
async fn a_start_that_a_message_joined_during_the_checks_is_no_unused_one() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    let (ready, waits) = gate();
    rig.sessions.input_ready.once(waits);
    rig.agents.warm(PROJECT, &task).unwrap();
    until(|| !rig.sessions.called("input_ready").is_empty()).await;
    let checks = async {
        rig.agents.end_closed();
        rig.agents.end_closed();
        ready.send(true).unwrap();
    };
    // The message is there first, and waits for the start.
    let (joined, ()) = tokio::join!(rig.start(&task), checks);
    rig.agents.end_closed();
    rig.agents.end_closed();
    assert!(rig.killed().is_empty());
    assert_eq!(rig.spawned_ids(), [joined.unwrap()]);
}

#[tokio::test]
async fn says_how_the_chosen_agent_publishes() {
    let rig = Rig::new();
    let tool = |project: &str| {
        let publishing = rig.agents.publishing(project).unwrap();
        publishing.map(|publishing| publishing.tool().to_owned())
    };
    assert_eq!(tool(PROJECT), None);
    rig.designer.change(|facts| facts.publishes = true);
    assert_eq!(tool(PROJECT).as_deref(), Some("Publish"));
    assert_eq!(tool("gone"), None);
    rig.choose(json!({ "agent": "unknown" }));
    assert_eq!(tool(PROJECT), None);
    rig.choose_none();
    assert_eq!(tool(PROJECT), None);
}

#[tokio::test]
async fn refuses_an_agent_that_cannot_draw() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    rig.designer
        .change(|facts| facts.tools_blocked = Some("The tools are blocked."));
    assert_eq!(rig.refusal(&task).await, "The tools are blocked.");
    rig.choose(json!({ "agent": "unknown" }));
    assert_eq!(
        rig.refusal(&task).await,
        "Kangentic does not know the agent \"unknown\". Choose another Design agent in Settings, Artifacts."
    );
    assert!(rig.spawned().is_empty() && rig.files.names_in(SESSIONS).is_err());

    // The settings are read again after the wait for the agent before.
    let rig = Rig::new();
    let task = rig.databases.add_task();
    let first = rig.start(&task).await.unwrap();
    let (exit, waits) = gate();
    rig.sessions.exits.once(waits);
    let ended = rig.agents.end_session(&first);
    let second = rig.begin(&task);
    until(|| rig.agents.is_starting(&task)).await;
    rig.choose_none();
    exit.send(()).unwrap();
    ended.await.unwrap();
    assert_eq!(
        refusal(second.await.unwrap()),
        "No Design agent is set. Choose one in Settings, Artifacts."
    );
}

#[tokio::test]
async fn an_agent_on_a_host_has_the_shell_and_the_account_of_the_host() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    let place = CliPlace::Ssh(SshCliPlace {
        host_id: "host-a".to_owned(),
        home: "/home/dev".to_owned(),
        shell_name: "zsh".to_owned(),
        local_home: String::new(),
        roots: Vec::new(),
        linux_cli_path: None,
        files: None,
    });
    let target = json!({
        "kind": "ssh", "hostId": "host-a", "home": "/home/dev", "shellName": "zsh", "localHome": "", "roots": [],
        "linuxCliPath": "claude",
    });
    // A host starts the program by its name.
    let cli_target = CliTarget::new(place, "claude");
    *rig.places.cli_target.lock().unwrap() = Some(cli_target.clone());
    rig.keep(&task, json!({ "cliTarget": target.to_string() }));
    *rig.sessions.scrollback.lock().unwrap() = Some("No conversation found".to_owned());
    rig.start(&task).await.unwrap();
    assert!(rig.host.accounts_asked.lock().unwrap().is_empty());
    for (command, input) in rig.commands().iter().zip(rig.spawned()) {
        assert_eq!(
            (command.cli_target.as_ref(), &command.account),
            (Some(&cli_target), &None)
        );
        assert_eq!(command.shell, "zsh");
        let input = serde_json::to_value(input).unwrap();
        assert_eq!(
            (&input["shell"], &input["cliTarget"]),
            (&json!("zsh"), &target)
        );
    }
    let tags = json!({ "agent": "claude", "resume_cause": "no_conversation", "cli_place": "ssh" });
    assert_eq!(rig.reports.take_messages()[0][1], tags);
}

#[tokio::test]
async fn runs_on_the_account_that_was_found() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    let account = DesignAccount {
        id: "account-2".to_owned(),
        kind: AgentAccountKind::Folder.into(),
        env: IndexMap::new(),
    };
    *rig.host.account.lock().unwrap() = Some(account.clone());
    let session = rig.start(&task).await.unwrap();
    assert_eq!(
        *rig.host.accounts_asked.lock().unwrap(),
        [json!(["claude", null, null])]
    );
    assert_eq!(rig.commands()[0].account.as_ref(), Some(&account));
    let input = serde_json::to_value(&rig.spawned()[0]).unwrap();
    assert_eq!(
        (&input["accountId"], &input["accountKind"]),
        (&json!("account-2"), &json!("folder"))
    );
    rig.message(&session);
    assert_eq!(rig.kept(&task).unwrap()["accountId"], "account-2");
}

#[tokio::test]
async fn a_spawn_that_fails_keeps_its_folder_and_gives_up_the_files_of_the_host() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    *rig.places.fetches.lock().unwrap() = Some(false);
    *rig.sessions.spawn_error.lock().unwrap() = Some("no terminal");
    let error = rig.start(&task).await.unwrap_err();
    assert_eq!(error.to_string(), "no terminal");
    assert!(rig.places.abandoned.load(Ordering::Relaxed));
    assert_eq!(rig.files.names_in(SESSIONS).unwrap().len(), 1);
    assert!(rig.designer.released.lock().unwrap().is_empty() && rig.killed().is_empty());
}

#[tokio::test]
async fn a_canvas_sheet_that_cannot_be_written_stops_no_start() {
    let rig = Rig::new();
    rig.host.fails_to_write_sheet.store(true, Ordering::Relaxed);
    rig.start(&rig.databases.add_task()).await.unwrap();
    until(|| !rig.reports.stages().is_empty()).await;
    assert_eq!(rig.reports.stages(), ["canvas_sheet"]);
    let level = rig.reports.errors.lock().unwrap()[0].1.level;
    assert_eq!(level, ReportLevel::Warning);
}

#[tokio::test]
async fn a_start_called_off_before_its_spawn_takes_its_command_back() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    let (agents, ends) = (Arc::downgrade(&rig.agents), task.clone());
    let calls_off = move || {
        if let Some(agents) = agents.upgrade() {
            drop(agents.end_for(Some(PROJECT), &ends));
        }
    };
    *rig.designer.on_env.lock().unwrap() = Some(Box::new(calls_off));
    assert_eq!(rig.refusal(&task).await, MOVED_ON);
    assert_eq!(rig.designer.released.lock().unwrap().len(), 1);
    assert!(rig.spawned().is_empty() && rig.files.names_in(SESSIONS).is_err());
}

#[tokio::test]
async fn looks_for_a_refused_conversation_before_and_after_the_wait_for_the_input_box() {
    const REFUSAL: &str = "No conversation found with session ID: conversation-1";
    for is_early in [true, false] {
        let rig = Rig::new();
        let task = rig.databases.add_task();
        rig.keep(&task, json!({}));
        let prints = move |sessions: &FakeSessions, _: &str| {
            *sessions.scrollback.lock().unwrap() = Some(REFUSAL.to_owned());
            true
        };
        if is_early {
            rig.sessions.agent_ready.always(prints);
        } else {
            rig.sessions.input_ready.always(prints);
        }
        let session = rig.start(&task).await.unwrap();
        let [first, second] = &rig.spawned_ids()[..] else {
            panic!("two spawns");
        };
        assert_eq!((second, &rig.killed()[..]), (&session, from_ref(first)));
        let waited = rig.sessions.called("input_ready");
        assert_eq!(waited.len(), if is_early { 1 } else { 2 });
    }
}
