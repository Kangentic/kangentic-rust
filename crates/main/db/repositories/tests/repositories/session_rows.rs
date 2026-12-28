//! The sessions table.

use std::cmp::Reverse;
use std::collections::HashMap;

use indexmap::IndexMap;
use kangentic_database::DatabaseKind::Project;
use kangentic_db_repositories::{
    AppliedSettings, HELD_PAUSE_SOURCES, SessionRepository, StatusChange, StoredTurnPosition,
    ToolCallTotals, parse_carried_owner_turn, parse_stored_turn_position, parse_tool_breakdown,
    resolve_own_session_record, serialize_owed_messages,
};
use kangentic_port_fixtures::load;
use kangentic_shared_types::{Number, PerToolStat, SessionRecordStatus, SuspendedBy};
use serde::Deserialize;
use serde_json::Value;

use crate::harness::{CRATE, Values, answer, replay};

#[test]
fn stored_turns() {
    for case in load(CRATE, "stored-turn-position") {
        let text: Option<String> = case.argument(0);
        case.assert_returns(&parse_stored_turn_position(text.as_deref()));
    }
    for case in load(CRATE, "carried-owner-turn") {
        let text: Option<String> = case.argument(0);
        case.assert_returns(&parse_carried_owner_turn(text.as_deref()));
    }
}

#[test]
fn stored_tool_breakdowns() {
    for case in load(CRATE, "parse-tool-breakdown") {
        let text: Option<String> = case.argument(0);
        case.assert_returns(&parse_tool_breakdown(text.as_deref()));
    }
}

#[test]
fn owed_messages_and_held_pauses() {
    for case in load(CRATE, "serialize-owed-messages") {
        let (lane, messages): (String, Vec<_>) = (case.argument(0), case.argument(1));
        case.assert_result(&serialize_owed_messages(&lane, &messages));
    }
    for case in load(CRATE, "held-pause-sources") {
        case.assert_returns(&HELD_PAUSE_SOURCES);
    }
}

/// `mergeToolBreakdowns`, for tools with ASCII names. Another crate ports it.
fn merge(groups: Vec<Vec<PerToolStat>>) -> Vec<PerToolStat> {
    let mut by_tool: IndexMap<String, PerToolStat> = IndexMap::new();
    let add = |sum: &mut Option<Number>, value: Option<Number>| {
        if let Some(value) = value {
            *sum = Some(sum.unwrap_or(Number::ZERO) + value);
        }
    };
    for row in groups.into_iter().flatten() {
        let Some(sum) = by_tool.get_mut(&row.tool_name) else {
            by_tool.insert(row.tool_name.clone(), row);
            continue;
        };
        sum.call_count += row.call_count;
        sum.interrupted_count += row.interrupted_count;
        sum.total_duration_ms += row.total_duration_ms;
        add(&mut sum.waited_count, row.waited_count);
        add(&mut sum.cost_usd, row.cost_usd);
        add(&mut sum.input_tokens, row.input_tokens);
        add(&mut sum.output_tokens, row.output_tokens);
        add(&mut sum.result_tokens, row.result_tokens);
    }
    let mut rows: Vec<PerToolStat> = by_tool.into_values().collect();
    rows.sort_by_key(|row| (Reverse(row.call_count.as_i64()), row.tool_name.clone()));
    rows
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Tokens {
    total_input_tokens: Number,
    total_output_tokens: Number,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Counts {
    tool_call_count: Number,
    tool_breakdown: Vec<PerToolStat>,
}

/// `compareAndUpdateStatus`, whose last argument has only the columns to write.
fn compare_and_update_status(
    sessions: &SessionRepository<'_>,
    values: &Values<'_>,
) -> crate::harness::Answer {
    let expected = match values.get::<Value>(1) {
        list @ Value::Array(_) => serde_json::from_value(list).unwrap(),
        _ => vec![values.get::<SessionRecordStatus>(1)],
    };
    let extra: Value = values.get(3);
    let text = |name: &str| extra.get(name).and_then(Value::as_str);
    let change = StatusChange {
        exit_code: extra
            .get("exit_code")
            .and_then(Value::as_f64)
            .map(Number::new),
        suspended_at: text("suspended_at"),
        exited_at: text("exited_at"),
        suspended_by: extra
            .get("suspended_by")
            .map(|by| serde_json::from_value::<Option<SuspendedBy>>(by.clone()).unwrap()),
        clear_agent_session_id: extra.get("agent_session_id") == Some(&Value::Null),
    };
    answer(sessions.compare_and_update_status(&values.text(0), &expected, values.get(2), change))
}

#[test]
#[expect(clippy::too_many_lines, reason = "one line for each method")]
fn sessions() {
    replay("sessions", Project, |world, method, values| {
        let sessions = SessionRepository::new(&world.connection, &world.stamps);
        let text = |index| values.text(index);
        let optional = |index| values.optional_text(index);
        match method {
            "insert" => answer(sessions.insert(values.get(0))),
            "compareAndUpdateStatus" => compare_and_update_status(&sessions, values),
            "updateAgentSessionId" => answer(sessions.update_agent_session_id(&text(0), &text(1))),
            "setTranscriptPath" => answer(sessions.set_transcript_path(&text(0), &text(1))),
            "fillTranscriptPath" => answer(sessions.fill_transcript_path(&text(0), &text(1))),
            "setOpenTurn" => {
                let position: Option<StoredTurnPosition> = values.get(1);
                answer(sessions.set_open_turn(&text(0), position.as_ref()))
            }
            "carryOpenTurn" => answer(sessions.carry_open_turn(&text(0), &text(1))),
            "takeCarriedOwnerTurn" => answer(sessions.take_carried_owner_turn(&text(0))),
            "getResumable" => answer(sessions.get_resumable()),
            "markAllRunningAsOrphaned" => answer(sessions.mark_all_running_as_orphaned()),
            "markRunningAsOrphanedExcluding" => {
                answer(sessions.mark_running_as_orphaned_excluding(&values.get(0), &values.get(1)))
            }
            "markAgentNeverRan" => answer(sessions.mark_agent_never_ran(&text(0))),
            "clearAgentNeverRan" => answer(sessions.clear_agent_never_ran(&text(0))),
            "markPromptOwed" => answer(sessions.mark_prompt_owed(&text(0), &text(1))),
            "markMessagesOwed" => {
                answer(sessions.mark_messages_owed(&text(0), &text(1), &values.get::<Vec<_>>(2)))
            }
            "clearQueuedMarks" => answer(sessions.clear_queued_marks(&text(0))),
            "getRunningRemote" => answer(sessions.get_running_remote()),
            "getOrphaned" => answer(sessions.get_orphaned()),
            "getInterruptedExited" => answer(sessions.get_interrupted_exited()),
            "listIdsForTask" => answer(sessions.list_ids_for_task(&text(0))),
            "deleteByTaskId" => answer(sessions.delete_by_task_id(&text(0))),
            "updateCwd" => answer(sessions.update_cwd(&text(0), &text(1))),
            "listAll" => answer(sessions.list_all()),
            "getLatestForTask" => answer(sessions.get_latest_for_task(&text(0))),
            "listForTaskNewestFirst" => answer(sessions.list_for_task_newest_first(&text(0))),
            "listTaskReportRecords" => answer(sessions.list_task_report_records(&text(0))),
            "listCliTargetsOfTasks" => {
                answer(sessions.list_cli_targets_of_tasks(&values.get::<Vec<_>>(0)))
            }
            "getLatestAgentSessionForTask" => {
                answer(sessions.get_latest_agent_session_for_task(&text(0)))
            }
            "getLatestForTaskByTypeAndIsolation" => {
                let lane = optional(2);
                let (task, kind) = (text(0), text(1));
                answer(sessions.get_latest_for_task_by_type_and_isolation(
                    &task,
                    &kind,
                    lane.as_deref(),
                ))
            }
            "listIsolatedSince" => answer(sessions.list_isolated_since(&text(0), &text(1))),
            "listEarlierRunRecords" => answer(sessions.list_earlier_run_records(
                &text(0),
                optional(1).as_deref(),
                &text(2),
            )),
            "hasEarlierRecordOfConversation" => {
                answer(sessions.has_earlier_record_of_conversation(&text(0), &text(1)))
            }
            "getEarlierRunToolTotals" => {
                let lane = optional(1);
                answer(sessions.get_earlier_run_tool_totals(
                    &text(0),
                    lane.as_deref(),
                    &text(2),
                    &merge,
                ))
            }
            "findByAnyId" => answer(sessions.find_by_any_id(&text(0))),
            "resolveOwnSessionRecord" => answer(resolve_own_session_record(
                &sessions,
                optional(0).as_deref(),
                &text(1),
            )),
            "getHeldPausedTaskIds" => answer(sessions.get_held_paused_task_ids()),
            "listAllSessionIds" => answer(sessions.list_all_session_ids()),
            "updateMetrics" => answer(sessions.update_metrics(&text(0), &values.get(1))),
            "updateAppliedSettings" => {
                let applied: Value = values.get(1);
                answer(sessions.update_applied_settings(
                    &text(0),
                    AppliedSettings {
                        model: applied.get("model").map(Value::as_str),
                        effort: applied.get("effort").map(Value::as_str),
                    },
                ))
            }
            "updatePtyGrid" => answer(sessions.update_pty_grid(&text(0), values.get(1))),
            "markLaunchFailed" => answer(sessions.mark_launch_failed(&text(0))),
            "markConversationMissing" => answer(sessions.mark_conversation_missing(&text(0))),
            "setStartBlockedReason" => {
                answer(sessions.set_start_blocked_reason(&text(0), values.get(1)))
            }
            "updateTranscriptTokens" => {
                let tokens: Tokens = values.get(1);
                let (input, output) = (tokens.total_input_tokens, tokens.total_output_tokens);
                answer(sessions.update_transcript_tokens(&text(0), input, output))
            }
            "updateTranscriptToolCounts" => {
                let counts: Counts = values.get(1);
                let totals = ToolCallTotals {
                    tool_call_count: counts.tool_call_count,
                    tool_breakdown: counts.tool_breakdown,
                };
                answer(sessions.update_transcript_tool_counts(&text(0), &totals))
            }
            "mergeTranscriptResultTokens" => {
                let tokens: HashMap<String, Number> = values.get(1);
                answer(sessions.merge_transcript_result_tokens(&text(0), &tokens))
            }
            "markResultTokensRead" => answer(sessions.mark_result_tokens_read(&text(0))),
            "listToolBreakdownRecordIds" => answer(sessions.list_tool_breakdown_record_ids()),
            "patchToolBreakdownDurations" => {
                answer(sessions.patch_tool_breakdown_durations(&text(0), &values.get::<Vec<_>>(1)))
            }
            "updateGitStats" => answer(sessions.update_git_stats(&text(0), values.get(1))),
            "setTaskGitStats" => {
                let ids: Vec<String> = values.get(0);
                answer(sessions.set_task_git_stats(&ids, &text(1), values.get(2)))
            }
            "getSummaryForTask" => answer(sessions.get_summary_for_task(&text(0), &merge)),
            "listAllSummaries" => answer(sessions.list_all_summaries(&merge)),
            other => panic!("{other}"),
        }
    });
}
