//! What each session has under way, its usage windows, and its usage.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use kangentic_shared_types::{Number, PerToolStat, SessionEvent, SessionUsage, SessionUsagePatch};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::{Step, assert_scripts, json as answer, load, steps};
use crate::{
    EventLogs, OpenWorkLedger, RateLimitLedger, UsageAccumulator, replay_tool_breakdowns,
    with_rate_limit_agent,
};

#[test]
fn lists_what_is_under_way() {
    assert_scripts("open-work", open_work_answer);
    assert_scripts("newer/open-work", open_work_answer);
}

fn open_work_answer(ledger: &mut OpenWorkLedger, step: &Step) -> Value {
    let session_id = step.text(0);
    match step.method.as_str() {
        "observe" => ledger.observe(&session_id, &step.argument::<SessionEvent>(1)),
        "noteHoldingShell" => {
            ledger.note_holding_shell(
                &session_id,
                &step.text(1),
                step.argument(2),
                step.argument(3),
            );
        }
        "closeShells" => {
            let shell_ids: Vec<String> = step.argument(1);
            ledger.close_shells(&session_id, shell_ids.iter().map(String::as_str));
        }
        "expiredShellIds" => {
            return answer(ledger.expired_shell_ids(&session_id, step.argument(1)));
        }
        "closeToolCallById" => ledger.close_tool_call_by_id(&session_id, &step.text(1)),
        "noteInterrupted" => ledger.note_interrupted(&session_id),
        "deferExpiry" => ledger.defer_expiry(&session_id, step.argument(1)),
        "forget" => ledger.forget(&session_id),
        "get" => return answer(ledger.get(&session_id)),
        other => panic!("{other}"),
    }
    Value::Null
}

#[test]
fn numbers_the_resets_of_usage_windows() {
    assert_scripts("rate-limits", |ledger: &mut RateLimitLedger, step| {
        match step.method.as_str() {
            "stamp" => return answer(ledger.stamp(&step.text(0), step.argument(1))),
            "currentGeneration" => return answer(ledger.current_generation(&step.text(0))),
            "removeSession" => ledger.remove_session(&step.text(0)),
            other => panic!("{other}"),
        }
        Value::Null
    });
}

#[test]
fn marks_usage_windows_with_their_agent() {
    for case in load("rate-limit-agent") {
        let agent_name: Option<String> = case.argument(1);
        let account_id: Option<String> = case.argument(2);
        case.assert_returns(&with_rate_limit_agent(
            case.argument(0),
            agent_name.as_deref(),
            account_id.as_deref(),
        ));
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct KnownWindow {
    model_id: String,
    context_window_size: Number,
}

fn run_usage(accumulator: &mut UsageAccumulator, step: &Step) -> Value {
    match step.method.as_str() {
        "setSessionUsage" => {
            return answer(
                accumulator.set_session_usage(&step.text(0), step.argument::<SessionUsagePatch>(1)),
            );
        }
        "replaceSessionUsage" => {
            // The original gives nothing back here.
            accumulator.replace_session_usage(&step.text(0), step.argument::<SessionUsage>(1));
        }
        "recordKnownWindow" => {
            let model_id: Option<String> = step.argument(0);
            return answer(accumulator.record_known_window(model_id.as_deref(), step.argument(1)));
        }
        "getKnownWindow" => {
            let model_id: Option<String> = step.argument(0);
            return answer(accumulator.known_window(model_id.as_deref()));
        }
        "hydrateKnownWindows" => {
            let entries: Vec<KnownWindow> = step.argument(0);
            let entries = entries
                .iter()
                .map(|entry| (entry.model_id.as_str(), entry.context_window_size));
            return answer(accumulator.hydrate_known_windows(entries));
        }
        "takeSessionsCaughtUpToReset" => {
            return answer(accumulator.take_sessions_caught_up_to_reset());
        }
        "getFirstReportedEffort" => {
            return answer(accumulator.first_reported_effort(&step.text(0)));
        }
        "getSessionUsage" => return answer(accumulator.session_usage(&step.text(0))),
        "removeSession" => accumulator.remove_session(&step.text(0)),
        "recordToolEvent" => {
            accumulator.record_tool_event(&step.text(0), &step.argument::<SessionEvent>(1));
        }
        "restoreRunTotals" => {
            let breakdown: Vec<PerToolStat> = step.argument(1);
            accumulator.restore_run_totals(&step.text(0), &breakdown, step.argument(2));
        }
        "getToolCallCount" => return answer(accumulator.tool_call_count(&step.text(0))),
        "getToolBreakdown" => return answer(accumulator.tool_breakdown(&step.text(0))),
        "recordCompaction" => accumulator.record_compaction(&step.text(0)),
        "getCompactionCount" => return answer(accumulator.compaction_count(&step.text(0))),
        other => panic!("{other}"),
    }
    Value::Null
}

#[test]
fn adds_up_usage_reports() {
    for case in load("usage-reports") {
        let mut accumulator = UsageAccumulator::default();
        let answers: Vec<Value> = steps(&case)
            .iter()
            .map(|step| {
                let given = run_usage(&mut accumulator, step);
                let held: Vec<_> = accumulator.usage_cache().iter().collect();
                json!([given, held])
            })
            .collect();
        case.assert_returns(&answers);
    }
}

#[test]
fn counts_and_times_tool_calls() {
    assert_scripts("tool-calls", run_usage);
}

/// Logs in memory. One that ends on `cut off` stops before its end.
#[derive(Default)]
struct FakeLogs {
    files: BTreeMap<String, Result<String, io::ErrorKind>>,
    looked_at: RefCell<Vec<String>>,
}

impl FakeLogs {
    fn text(&self, file: &Path) -> Result<String, io::ErrorKind> {
        let name = file.to_string_lossy().replace('\\', "/");
        self.looked_at.borrow_mut().push(name.clone());
        self.files
            .get(&name)
            .cloned()
            .unwrap_or(Err(io::ErrorKind::NotFound))
    }
}

impl EventLogs for FakeLogs {
    fn check(&self, file: &Path) -> io::Result<()> {
        self.text(file)?;
        Ok(())
    }

    fn read_records(&self, file: &Path, on_record: &mut dyn FnMut(&Map<String, Value>)) -> bool {
        let text = self.text(file).unwrap();
        for line in text.lines() {
            if line == "cut off" {
                return false;
            }
            if let Ok(Value::Object(record)) = serde_json::from_str(line) {
                on_record(&record);
            }
        }
        true
    }
}

#[test]
fn counts_the_calls_of_a_log_again() {
    for case in load("replayed-tool-calls") {
        let records: Vec<Value> = case.argument(0);
        let lines: Vec<String> = records.iter().map(Value::to_string).collect();
        let logs = FakeLogs {
            files: BTreeMap::from([(
                "/sessions/one/events.jsonl".to_owned(),
                Ok(lines.join("\n")),
            )]),
            ..FakeLogs::default()
        };
        let result = replay_tool_breakdowns(&logs, Path::new("/sessions"), &["one".to_owned()]);
        assert!(result.unreadable.is_empty());
        case.assert_returns(&result.breakdowns["one"]);
    }
}

#[test]
fn says_which_logs_it_could_not_read() {
    let call = r#"{"ts":1,"type":"tool_start","tool":"Bash"}
{"ts":5,"type":"tool_end","tool":"Bash"}"#;
    let logs = FakeLogs {
        files: BTreeMap::from([
            ("/s/whole/events.jsonl".to_owned(), Ok(call.to_owned())),
            (
                "/s/cut/events.jsonl".to_owned(),
                Ok(format!("{call}\ncut off")),
            ),
            (
                "/s/locked/events.jsonl".to_owned(),
                Err(io::ErrorKind::PermissionDenied),
            ),
            (
                "/s/file/events.jsonl".to_owned(),
                Err(io::ErrorKind::NotADirectory),
            ),
        ]),
        ..FakeLogs::default()
    };
    let ids = ["whole", "cut", "locked", "file", "gone", "../whole", ""].map(str::to_owned);
    let result = replay_tool_breakdowns(&logs, Path::new("/s"), &ids);
    assert_eq!(result.breakdowns.keys().collect::<Vec<_>>(), ["whole"]);
    assert_eq!(result.breakdowns["whole"][0].total_duration_ms, 4.0);
    assert_eq!(result.unreadable, ["cut", "locked"]);
    assert!(
        logs.looked_at
            .borrow()
            .iter()
            .all(|file| !file.contains(".."))
    );
}

/// Logs on a network share that does not answer (ERROR_BAD_NETPATH of Windows).
#[cfg(windows)]
struct AwayLogs;

#[cfg(windows)]
impl EventLogs for AwayLogs {
    fn check(&self, _file: &Path) -> io::Result<()> {
        Err(io::Error::from_raw_os_error(53))
    }

    fn read_records(&self, _file: &Path, _on_record: &mut dyn FnMut(&Map<String, Value>)) -> bool {
        false
    }
}

/// Such a log is not a missing one. The recount would be written down as done, and the counts would stay wrong.
#[cfg(windows)]
#[test]
fn a_log_on_a_network_share_that_does_not_answer_is_tried_again() {
    let result = replay_tool_breakdowns(&AwayLogs, Path::new("/s"), &["away".to_owned()]);
    assert_eq!(result.unreadable, ["away"]);
}
