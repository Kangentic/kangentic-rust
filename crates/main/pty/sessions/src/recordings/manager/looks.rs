//! Everything that can be read from the manager: `fixtures/recordings/looks.ts`.

use std::cell::RefCell;
use std::collections::HashMap;

use indexmap::IndexMap;
use kangentic_agent_launch::conversation::TranscriptAnchor;
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::manager::SessionManager;

const PROJECT: &str = "project-1";

fn plain(value: impl Serialize) -> Value {
    serde_json::to_value(value).unwrap()
}

pub fn anchor(anchor: Option<TranscriptAnchor>) -> Value {
    anchor.map_or(Value::Null, |anchor| {
        let mut fields =
            json!({ "agentSessionId": anchor.agent_session_id, "byteOffset": anchor.byte_offset });
        if anchor.opens_conversation {
            fields["opensConversation"] = json!(true);
        }
        fields
    })
}

fn names_of<T>(manager: &SessionManager, cache: IndexMap<String, T>) -> Value {
    plain(
        manager
            .of_project(cache, PROJECT)
            .into_keys()
            .collect::<Vec<_>>(),
    )
}

fn of_manager(manager: &SessionManager) -> Vec<(&'static str, Value)> {
    let free = manager.free_agent_slots();
    let free = if free.is_infinite() {
        "Infinity".to_owned()
    } else {
        free.to_string()
    };
    let inputs = manager.queued_inputs().into_iter();
    let queue: Vec<_> = inputs.map(|input| (input.id, input.command)).collect();
    let holders: Vec<_> = manager
        .column_holders()
        .into_iter()
        .map(|holder| {
            json!({ "projectId": holder.project_id, "taskId": holder.task_id, "sessionId": holder.session_id })
        })
        .collect();
    vec![
        ("queued", plain(manager.queued_count())),
        ("slotsInUse", plain(manager.agent_slots_in_use())),
        ("waitingForSlot", plain(manager.waiting_for_slot_count())),
        ("freeSlots", plain(free)),
        ("queue", plain(queue)),
        ("claims", plain(manager.column_claims(PROJECT))),
        ("holders", plain(holders)),
        ("counts", plain(manager.session_counts())),
        ("focused", plain(manager.focused_sessions())),
        ("mounted", plain(manager.mounted_sessions())),
        ("sessions", plain(manager.list_sessions())),
        ("localRunning", plain(manager.local_running_session_ids())),
        ("summaries", plain(manager.list_managed_summaries())),
        ("usages", plain(manager.usage_cache())),
        ("activities", plain(manager.activity_cache())),
        ("reasons", plain(manager.activity_reasons_cache())),
        ("events", plain(manager.events_cache())),
        ("firstOutputs", plain(manager.first_output_cache())),
        ("usagesOfProject", names_of(manager, manager.usage_cache())),
        (
            "activitiesOfProject",
            names_of(manager, manager.activity_cache()),
        ),
        (
            "reasonsOfProject",
            names_of(manager, manager.activity_reasons_cache()),
        ),
        ("eventsOfProject", names_of(manager, manager.events_cache())),
    ]
}

fn of_session(manager: &SessionManager, id: &str) -> Vec<(&'static str, Value)> {
    let (sessions, telemetry) = (manager.sessions(), manager.telemetry());
    let pastes = [10, 5_000].map(|characters| {
        let pattern = manager.paste_shown_as(id, characters);
        pattern.map(|pattern| pattern.as_str().to_owned())
    });
    vec![
        ("session", plain(sessions.session(id))),
        ("hidden", plain(manager.is_hidden(id))),
        ("launching", plain(manager.is_agent_launching(id))),
        ("neverRan", plain(manager.agent_never_ran(id))),
        ("shellDied", plain(manager.shell_died_before_launch(id))),
        ("startPending", plain(manager.agent_start_pending(id))),
        ("taskOpen", plain(manager.is_task_open(id))),
        ("writable", plain(manager.is_writable(id))),
        ("homeAccount", plain(manager.home_account_id(id))),
        ("draft", plain(manager.pending_draft(id))),
        ("lastUserInput", plain(manager.last_user_input_at(id))),
        ("dimensions", grid(manager.dimensions(id))),
        ("desktopDimensions", grid(manager.last_desktop_grid(id))),
        (
            "reportedTranscript",
            plain(manager.agent_reported_transcript_path(id)),
        ),
        ("reason", plain(manager.activity_reason(id))),
        ("turnAnchor", anchor(manager.current_turn_anchor(id))),
        ("workStartedAt", plain(manager.work_turn_started_at(id))),
        (
            "reportsCommands",
            plain(manager.reports_background_commands(id)),
        ),
        ("permissionOpen", plain(manager.permission_prompt_open(id))),
        ("keysBlocker", plain(manager.automated_keys_blocker(id))),
        ("openWork", plain(telemetry.open_work(id))),
        ("toolCalls", plain(telemetry.tool_call_count(id))),
        ("project", plain(sessions.session_project_id(id))),
        ("task", plain(sessions.session_task_id(id))),
        ("designFor", plain(manager.design_agent_for(id))),
        ("diedUnasked", plain(manager.agent_died_unasked(id))),
        ("terminalSlot", plain(manager.command_terminal_slot(id))),
        ("agentName", plain(sessions.session_agent_name(id))),
        ("endKeys", plain(manager.prompt_end_keys(id))),
        ("expectsTurn", plain(manager.expects_turn_after_submit(id))),
        ("pasteQueues", plain(manager.paste_queues_mid_turn(id))),
        ("pasteShown", plain(pastes)),
        ("commandCwd", plain(manager.command_cwd(id))),
        ("cliTarget", plain(manager.cli_target(id))),
        ("pathContext", plain(manager.path_context(id))),
        ("pasteMode", plain(manager.bracketed_paste_mode(id))),
        (
            "permissionMode",
            plain(sessions.session_permission_mode(id)),
        ),
        (
            "tearingDown",
            plain(sessions.is_session_teardown_in_flight(id)),
        ),
    ]
}

fn grid(grid: Option<kangentic_pty_lifecycle::session_row::Grid>) -> Value {
    grid.map_or(
        Value::Null,
        |grid| json!({ "cols": grid.cols, "rows": grid.rows }),
    )
}

fn of_task(manager: &SessionManager, id: &str) -> Vec<(&'static str, Value)> {
    let sessions = manager.sessions();
    let live = manager.find_live_session_by_task_id(id);
    let panes = manager.shell_panes_of_task(id);
    let panes: Vec<_> = panes.iter().map(|session| session.id.clone()).collect();
    vec![
        ("has", plain(sessions.has_session_for_task(id))),
        ("live", plain(live.map(|session| session.id))),
        ("hasLive", plain(sessions.has_live_session_for_task(id))),
        (
            "liveOrStarting",
            plain(manager.has_live_or_starting_session(id)),
        ),
        ("panes", plain(panes)),
    ]
}

/// JavaScript has one kind of number, so `5.0` reads as `5` from a recording.
fn as_recorded(value: Value) -> Value {
    match value {
        Value::Number(number) => match number.as_f64() {
            Some(float) if number.is_f64() && float.fract() == 0.0 && float.abs() < 9e15 => {
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "it is a whole number in range"
                )]
                let whole = float as i64;
                json!(whole)
            }
            _ => Value::Number(number),
        },
        Value::Array(values) => values.into_iter().map(as_recorded).collect(),
        Value::Object(fields) => fields
            .into_iter()
            .map(|(name, value)| (name, as_recorded(value)))
            .collect(),
        other => other,
    }
}

/// What reads differently than the last time, by name and id.
#[derive(Default)]
pub struct Looks(RefCell<HashMap<String, String>>);

impl Looks {
    pub fn changes(
        &self,
        manager: &SessionManager,
        session_ids: &[String],
        task_ids: &[String],
    ) -> Value {
        let mut changed = Map::new();
        let mut note = |key: String, value: Value| {
            let value = as_recorded(value);
            // By its text: the original's caches keep the order of their sessions.
            let text = value.to_string();
            if self.0.borrow().get(&key) != Some(&text) {
                self.0.borrow_mut().insert(key.clone(), text);
                changed.insert(key, value);
            }
        };
        for (name, value) in of_manager(manager) {
            note(name.to_owned(), value);
        }
        for id in session_ids {
            for (name, value) in of_session(manager, id) {
                note(format!("{id} {name}"), value);
            }
        }
        for id in task_ids {
            for (name, value) in of_task(manager, id) {
                note(format!("{id} {name}"), value);
            }
        }
        Value::Object(changed)
    }
}
