//! What sessions leave behind: transcripts, messages, moves, Command Terminal conversations and costs.

use kangentic_database::DatabaseKind::Project;
use kangentic_database::{SystemStamps, global_in_memory, project_in_memory};
use kangentic_db_repositories::{
    CommandTerminalHistoryRepository, DevPortListeners, DevPortRepository, HeldMessageCaller,
    MessageTarget, SentSessionMessageRepository, SessionRepository, TaskMoveRepository,
    TaskRepository, TranscriptRepository, TurnWindow, UsageHistoryRepository, UsageWindow,
    WorkflowHomeLinks,
};
use kangentic_shared_types::{Number, SentSessionMessageStatus};
use serde::Deserialize;
use serde_json::json;

use crate::harness::{answer, replay};

/// An agent that worked on while the app was replaced. Nothing of its pause is left.
#[test]
fn only_a_paused_session_runs_again() {
    let connection = project_in_memory(&SystemStamps).unwrap();
    connection
        .execute_batch(
            "INSERT INTO swimlanes (id, name, position, created_at) VALUES ('lane', 'Executing', 90, 't');
             INSERT INTO tasks (id, title, swimlane_id, position, created_at, updated_at) VALUES ('task', 'One', 'lane', 0, 't', 't');
             INSERT INTO sessions (id, task_id, session_type, command, cwd, status, started_at, suspended_at, suspended_by, agent_never_ran_at)
             VALUES ('paused', 'task', 'claude_agent', '', '', 'suspended', 't', 't', 'system', 't'),
                    ('ended', 'task', 'claude_agent', '', '', 'exited', 't', NULL, NULL, NULL)",
        )
        .unwrap();
    let sessions = SessionRepository::new(&connection, &SystemStamps);
    let row = |id: &str| -> (String, bool) {
        let sql = "SELECT status, coalesce(suspended_at, suspended_by, agent_never_ran_at) IS NULL FROM sessions WHERE id = ?";
        let read = |row: &rusqlite::Row<'_>| Ok((row.get(0)?, row.get(1)?));
        connection.query_row(sql, [id], read).unwrap()
    };
    assert!(sessions.mark_running_again("paused").unwrap());
    assert_eq!(row("paused"), ("running".to_owned(), true));
    for id in ["paused", "ended", "gone"] {
        assert!(!sessions.mark_running_again(id).unwrap(), "{id}");
    }
    assert_eq!(row("ended").0, "exited");
}

#[test]
fn transcripts() {
    replay("transcripts", Project, |world, method, values| {
        let transcripts = TranscriptRepository::new(&world.connection, &world.stamps);
        match method {
            "appendChunk" => answer(transcripts.append_chunk(&values.text(0), &values.text(1))),
            "getTranscriptText" => answer(transcripts.get_transcript_text(&values.text(0))),
            "getTranscriptTail" => {
                answer(transcripts.get_transcript_tail(&values.text(0), values.get(1)))
            }
            "getSizeBytes" => answer(transcripts.get_size_bytes(&values.text(0))),
            other => panic!("{other}"),
        }
    });
}

/// A transcript can have many megabytes, so its end comes from the newest pieces alone.
#[test]
fn the_end_of_a_transcript_needs_no_older_piece() {
    let connection = project_in_memory(&SystemStamps).unwrap();
    // The older piece is no text, so whoever reads it fails.
    connection
        .execute_batch(
            "INSERT INTO session_transcript_chunks (session_id, seq, chars, bytes, created_at, text)
             VALUES ('s', 1, 3, 3, 't1', x'ff'), ('s', 2, 3, 3, 't2', 'end')",
        )
        .unwrap();
    let transcripts = TranscriptRepository::new(&connection, &SystemStamps);
    let end = transcripts.get_transcript_tail("s", 2).unwrap().unwrap();
    assert_eq!(end.tail, "nd");
    assert!(transcripts.get_transcript_tail("s", 4).is_err());
}

#[test]
fn command_terminal_history() {
    #[derive(Deserialize)]
    struct Settings {
        model: Option<String>,
        effort: Option<String>,
    }
    replay(
        "command-terminal-history",
        Project,
        |world, method, values| {
            let history = CommandTerminalHistoryRepository::new(&world.connection, &world.stamps);
            let text = |index| values.text(index);
            match method {
                "recordConversation" => answer(history.record_conversation(&values.get(0))),
                "setGrid" => answer(history.set_grid(&text(0), values.get(1))),
                "setRuntimeSettings" => {
                    let Settings { model, effort } = values.get(1);
                    answer(history.set_runtime_settings(
                        &text(0),
                        model.as_deref(),
                        effort.as_deref(),
                    ))
                }
                "markTouched" => answer(history.mark_touched(&text(0))),
                "setLabel" => {
                    let (label, by_user) = (values.optional_text(1), values.get::<Option<bool>>(2));
                    answer(history.set_label(&text(0), label.as_deref(), by_user.unwrap_or(false)))
                }
                "setFirstPrompt" => answer(history.set_first_prompt(&text(0), &text(1))),
                "markEnded" => {
                    answer(history.mark_ended(&text(0), values.optional_text(1).as_deref()))
                }
                "delete" => answer(history.delete(&text(0))),
                "deleteUnusedExcept" => answer(history.delete_unused_except(&values.get(0))),
                "get" => answer(history.get(&text(0))),
                "listUsed" => answer(history.list_used()),
                "listOpenUsed" => answer(history.list_open_used()),
                "isOwnedElsewhere" => answer(history.is_owned_elsewhere(&text(0))),
                other => panic!("{other}"),
            }
        },
    );
}

/// The fields the original takes as one object, in either spelling.
#[derive(Deserialize)]
struct Sent {
    session_id: Option<String>,
    #[serde(rename = "taskId")]
    task_id: Option<String>,
    message: String,
    status: Option<SentSessionMessageStatus>,
    error: Option<String>,
    template: Option<bool>,
    #[serde(flatten)]
    caller: HeldMessageCaller,
}

#[derive(Deserialize)]
#[serde(
    tag = "agent",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
enum Target {
    Task { session_id: String },
    Design { task_id: String },
}

#[test]
fn sent_session_messages() {
    replay("sent-session-messages", Project, |world, method, values| {
        let messages = SentSessionMessageRepository::new(&world.connection, &world.stamps);
        match method {
            "insert" => {
                let sent: Sent = values.get(0);
                answer(messages.insert(
                    &sent.session_id.unwrap(),
                    &sent.caller,
                    &sent.message,
                    sent.status.unwrap(),
                    sent.error.as_deref(),
                ))
            }
            "insertForDesignAgent" => {
                let sent: Sent = values.get(0);
                answer(messages.insert_for_design_agent(
                    &sent.task_id.unwrap(),
                    &sent.caller,
                    &sent.message,
                    sent.status.unwrap(),
                    sent.error.as_deref(),
                ))
            }
            "insertHeld" => {
                let sent: Sent = values.get(0);
                let template = sent.template.unwrap_or(false);
                answer(messages.insert_held(
                    &sent.task_id.unwrap(),
                    &sent.caller,
                    &sent.message,
                    template,
                ))
            }
            "listHeldForTask" => answer(messages.list_held_for_task(&values.text(0))),
            "markDeliveredFromHold" => {
                answer(messages.mark_delivered_from_hold(&values.get::<Vec<_>>(0), &values.text(1)))
            }
            "markHeldFailed" => {
                answer(messages.mark_held_failed(&values.get::<Vec<_>>(0), &values.text(1)))
            }
            "markClearedForTask" => answer(messages.mark_cleared_for_task(&values.text(0))),
            "listForSession" => answer(messages.list_for_session(&values.text(0))),
            "listForTask" => answer(messages.list_for_task(&values.text(0))),
            "newestLandedAt" => {
                let target: Target = values.get(0);
                let target = match &target {
                    Target::Task { session_id } => MessageTarget::TaskAgent { session_id },
                    Target::Design { task_id } => MessageTarget::DesignAgent { task_id },
                };
                answer(messages.newest_landed_at(target, values.optional_text(1).as_deref()))
            }
            other => panic!("{other}"),
        }
    });
}

#[test]
fn task_moves() {
    replay("task-moves", Project, |world, method, values| {
        let moves = TaskMoveRepository::new(&world.connection);
        let text = |index| values.text(index);
        match method {
            "listCappedColumnTasks" => answer(moves.list_capped_column_tasks()),
            "visitStartedAt" => answer(moves.visit_started_at(&text(0), &text(1))),
            "currentVisit" => answer(moves.current_visit(&text(0), &text(1))),
            "hasEnteredOtherLane" => answer(moves.has_entered_other_lane(&text(0), &text(1))),
            "columnAt" => answer(moves.column_at(&text(0), &text(1))),
            "recentFinishedColumnVisits" => {
                // The original's visits are a `Map`, which the recorder writes as pairs.
                let recent = moves.recent_finished_column_visits(&text(0), values.get(1));
                answer(recent.map(|recent| {
                    let visits: Vec<_> = recent.visits.into_iter().collect();
                    json!({ "finished": recent.finished, "visits": visits })
                }))
            }
            "listForTask" => answer(moves.list_for_task(&text(0))),
            other => panic!("{other}"),
        }
    });
}

#[test]
fn usage_history() {
    replay("usage-history", Project, |world, method, values| {
        let usage = UsageHistoryRepository::new(&world.connection, &world.stamps);
        match method {
            "recordSessionUsage" => return answer(usage.record_session_usage(&values.get(0))),
            "deleteTask" => {
                let global = global_in_memory(&world.stamps).unwrap();
                let silent = DevPortListeners::default();
                let ports = DevPortRepository::new(&global, &world.stamps, &silent, &world.asked);
                let tasks = TaskRepository::new(&world.connection, &world.stamps);
                return answer(tasks.delete(&values.text(0), ports, &WorkflowHomeLinks::default()));
            }
            "updateGitStats" => {
                return answer(usage.update_git_stats(&values.text(0), values.get(1)));
            }
            "setTaskGitStats" => {
                let ids: Vec<String> = values.get(0);
                return answer(usage.set_task_git_stats(&ids, &values.text(1), values.get(2)));
            }
            _ => {}
        }
        // Every read begins with the stretch of time.
        let (since, until) = (values.optional_text(0), values.optional_text(1));
        let window = UsageWindow {
            since: since.as_deref(),
            until: until.as_deref(),
        };
        let turns = || TurnWindow {
            since_ms: values.get::<Option<Number>>(2),
            until_ms: values.get(3),
        };
        match method {
            "getUsageTotals" => answer(usage.get_usage_totals(window)),
            "listUsageRollup" => answer(usage.list_usage_rollup(window, turns())),
            "listDesignAgentGroups" => answer(usage.list_design_agent_groups(window, turns())),
            "listUsageCostGroups" => answer(usage.list_usage_cost_groups(window, values.get(2))),
            "countSessionsRepresented" => {
                answer(usage.count_sessions_represented(window, &values.get::<Vec<_>>(2)))
            }
            "sumSessionsRepresented" => {
                answer(usage.sum_sessions_represented(window, &values.get::<Vec<_>>(2)))
            }
            other => panic!("{other}"),
        }
    });
}
