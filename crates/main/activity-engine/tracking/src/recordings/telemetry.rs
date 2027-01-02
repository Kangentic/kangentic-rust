//! What is known of the running sessions, over a replay of the original's engine.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};

use kangentic_shared_types::{
    ActivityReason, ActivityState, ActivityStatsSnapshot, Number, PerToolStat, SessionEvent,
    SessionStartReport, SessionUsage,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use super::engine_replay::ReplayedEngine;
use super::shells::root_of;
use super::{Step, json as answer, load};
use crate::background_shell::process_tree::ProcessInfo;
use crate::background_shell::{
    BgShellWatcherOptions, OutputFileSample, OutputFiles, ProcessProbe, RootProcess,
};
use crate::timers::{Clock, ManualClock};
use crate::{
    ActivitySource, AgentSessionIdReport, CommandReader, DebugSnapshots, EndedTurn, SessionParser,
    SessionTelemetry, ShellWatch, TelemetryHost, TelemetryParts, TurnStartCause,
};

/// `parserOf` of `fixtures/record/telemetry.ts`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is one fact of an adapter"
)]
struct Parser {
    from_hook: bool,
    follows: bool,
    start_hooks: bool,
    confirms: bool,
    kind: Option<ActivitySource>,
    idle_prompt_ends: bool,
}

impl SessionParser for Parser {
    fn session_id_from_hook(&self, hook_context: &str) -> Option<String> {
        let id = match hook_context {
            "" => "agent-empty",
            context => context.strip_prefix("id ")?,
        };
        self.from_hook.then(|| id.to_owned())
    }

    fn follows_session_start_moves(&self) -> bool {
        self.follows
    }

    fn reads_session_start_hooks(&self) -> bool {
        self.start_hooks
    }

    fn session_start_of_line(&self, line: &str) -> Option<SessionStartReport> {
        let record: Value = serde_json::from_str(line).ok()?;
        let context = record["hookContext"].as_str()?;
        let is_start = self.start_hooks && record["type"] == "session_start";
        is_start.then(|| serde_json::from_str(context).unwrap())
    }

    fn confirms_background_moves(&self) -> bool {
        self.confirms
    }

    fn activity_source(&self) -> Option<ActivitySource> {
        self.kind
    }

    fn idle_prompt_ends_open_turn(&self) -> bool {
        self.idle_prompt_ends
    }
}

/// The commands the stories use.
struct Commands;

impl CommandReader for Commands {
    fn opens_pull_request(&self, command: &str) -> bool {
        command == "gh pr create --fill"
    }

    fn pushed_branch(&self, command: &str, possibly_truncated: bool) -> Option<String> {
        assert!(!possibly_truncated);
        (command == "git push origin feature/login").then(|| "feature/login".to_owned())
    }

    fn hook_detail_cap(&self) -> usize {
        2000
    }
}

type Answer = Box<dyn FnOnce(bool)>;

/// The telemetry's owner and the computer: facts a story sets, and the calls the telemetry made back.
struct World {
    clock: Rc<ManualClock>,
    facts: RefCell<HashMap<String, Value>>,
    calls: RefCell<Vec<Value>>,
    telemetry: OnceCell<Weak<SessionTelemetry>>,
    is_in_step: Cell<bool>,
    /// What the original answers through a promise, once the step is over.
    answers: RefCell<Vec<(Answer, bool)>>,
}

impl World {
    fn fact<T: DeserializeOwned + Default>(&self, name: &str) -> T {
        let value = self.facts.borrow().get(name).cloned().unwrap_or_default();
        serde_json::from_value::<Option<T>>(value)
            .unwrap()
            .unwrap_or_default()
    }

    fn is_listed(&self, name: &str, id: &str) -> bool {
        self.fact::<Vec<String>>(name)
            .iter()
            .any(|listed| listed == id)
    }

    /// Notes a call, and takes the step a story wants in the middle of it.
    fn called(&self, call: Value) {
        let during: Value = self.fact("during");
        let takes_step = !during.is_null() && during["call"] == call[0];
        self.calls.borrow_mut().push(call);
        if takes_step {
            self.facts.borrow_mut().remove("during");
            let telemetry = self.telemetry.get().and_then(Weak::upgrade).unwrap();
            let answer = perform(&telemetry, self, &step_of(&during["step"]));
            self.calls.borrow_mut().push(json!(["during", answer]));
        }
    }
}

impl TelemetryHost for World {
    fn on_usage_change(&self, session_id: &str, usage: &SessionUsage) {
        self.called(json!(["usage", session_id, usage]));
    }

    fn on_activity_change(
        &self,
        session_id: &str,
        activity: ActivityState,
        reason: &ActivityReason,
    ) {
        self.called(json!(["activity", session_id, activity, reason]));
    }

    fn on_reason_change(&self, session_id: &str, activity: ActivityState, reason: &ActivityReason) {
        self.called(json!(["reason", session_id, activity, reason]));
    }

    fn on_turn_ended(&self, session_id: &str, turn: EndedTurn, held_reported: bool) {
        let EndedTurn {
            started_at,
            work_serial,
        } = turn;
        self.called(json!([
            "turnEnded",
            session_id,
            started_at,
            work_serial,
            held_reported
        ]));
    }

    fn on_turn_ended_held(&self, session_id: &str, turn: EndedTurn) {
        self.called(json!([
            "turnEndedHeld",
            session_id,
            turn.started_at,
            turn.work_serial
        ]));
    }

    fn on_turn_started(&self, session_id: &str, started_at: Number, cause: TurnStartCause) {
        self.called(json!(["turnStarted", session_id, started_at, cause]));
    }

    fn on_event(&self, session_id: &str, event: &SessionEvent) {
        self.called(json!(["event", session_id, event]));
    }

    fn on_idle_timeout(&self, session_id: &str) {
        self.called(json!(["idleTimeout", session_id]));
    }

    fn on_plan_exit(&self, session_id: &str) {
        self.called(json!(["planExit", session_id]));
    }

    fn on_pull_request_candidate(&self, session_id: &str) {
        self.called(json!(["pullRequest", session_id]));
    }

    fn on_branch_pushed(&self, session_id: &str, branch: &str) {
        self.called(json!(["pushed", session_id, branch]));
    }

    fn on_artifact_published(&self, session_id: &str, urls: &[String], title: Option<&str>) {
        self.called(json!(["published", session_id, urls, title]));
    }

    fn on_artifact_published_without_link(&self, session_id: &str) {
        self.called(json!(["publishedWithoutLink", session_id]));
    }

    fn on_agent_session_id(
        &self,
        session_id: &str,
        agent_session_id: &str,
        report: AgentSessionIdReport,
    ) {
        let mut ids: Map<String, Value> = self.fact("agentIds");
        ids.insert(session_id.to_owned(), json!(agent_session_id));
        self.facts
            .borrow_mut()
            .insert("agentIds".to_owned(), Value::Object(ids));
        let AgentSessionIdReport {
            source,
            conversation_moved,
            inferred,
        } = report;
        self.called(json!([
            "agentId",
            session_id,
            agent_session_id,
            source,
            conversation_moved,
            inferred
        ]));
    }

    fn agent_session_id_of(&self, session_id: &str) -> Option<String> {
        self.fact::<HashMap<String, String>>("agentIds")
            .remove(session_id)
    }

    fn on_session_start_transcript_path(
        &self,
        session_id: &str,
        agent_session_id: &str,
        transcript_path: &str,
    ) {
        self.called(json!([
            "transcriptPath",
            session_id,
            agent_session_id,
            transcript_path
        ]));
    }

    fn confirm_background_move(&self, session_id: &str, from: &str, to: &str, done: Answer) {
        self.called(json!(["confirmMove", session_id, from, to]));
        let moved = self.fact::<Value>("moves") == json!(true);
        if self.is_in_step.get() {
            self.answers.borrow_mut().push((done, moved));
        } else {
            done(moved);
        }
    }

    fn request_suspend(&self, session_id: &str) {
        self.called(json!(["suspend", session_id]));
    }

    fn is_session_running(&self, session_id: &str) -> bool {
        !self.is_listed("stopped", session_id)
    }

    fn is_idle_timeout_exempt(&self, session_id: &str) -> bool {
        self.is_listed("exempt", session_id)
    }

    fn is_task_open(&self, session_id: &str) -> bool {
        self.is_listed("open", session_id)
    }

    fn is_activity_held(&self, session_id: &str) -> bool {
        self.is_listed("held", session_id)
    }

    fn session_root_process(&self, session_id: &str) -> Option<RootProcess> {
        root_of(self.fact("roots"), session_id)
    }

    fn background_shell_output_file(&self, _session_id: &str, _shell_id: &str) -> Option<PathBuf> {
        None
    }

    fn terminated_background_shells(&self, _session_id: &str, shell_ids: &[String]) -> Vec<String> {
        let mut terminated = shell_ids.to_vec();
        terminated.retain(|shell_id| self.is_listed("terminated", shell_id));
        terminated
    }

    fn reports_background_shell_ends(&self, session_id: &str) -> bool {
        self.is_listed("reportsEnds", session_id)
    }

    fn rejected_permission_tools(
        &self,
        session_id: &str,
        tool_ids: &[&str],
        since_ms: Number,
    ) -> Vec<String> {
        self.called(json!(["rejected", session_id, tool_ids, since_ms]));
        let rejected = tool_ids.iter().filter(|id| self.is_listed("rejected", id));
        rejected.map(|&id| id.to_owned()).collect()
    }

    fn approves_plan_automatically(&self, _session_id: &str) -> bool {
        self.fact("approves")
    }

    fn may_approve_plan_tool(&self, _session_id: &str, tool: &str) -> bool {
        tool.starts_with("mcp__")
    }

    fn is_agent_absence_candidate(&self, session_id: &str) -> bool {
        self.is_listed("candidates", session_id)
    }

    fn retire_agentless_session(&self, session_id: &str) {
        self.called(json!(["retire", session_id]));
    }
}

impl DebugSnapshots for World {
    fn folder(&self) -> Option<PathBuf> {
        self.fact::<Option<String>>("dumpFolder").map(PathBuf::from)
    }

    fn write(&self, folder: &Path, session_id: &str, snapshot: ActivityStatsSnapshot) {
        self.called(json!(["snapshot", folder, session_id, snapshot]));
    }
}

impl ProcessProbe for World {
    fn is_alive(&self, pid: u32) -> bool {
        let processes: Vec<ProcessInfo> = self.fact("processes");
        processes.iter().any(|info| info.pid == pid)
    }

    fn list_all(&self, done: Box<dyn FnOnce(Vec<ProcessInfo>)>) {
        done(self.fact("processes"));
    }

    fn dispose(&self) {}
}

impl OutputFiles for World {
    fn sample(&self, _file: &Path) -> Option<OutputFileSample> {
        None
    }
}

fn step_of(step: &Value) -> Step {
    let mut values = step.as_array().unwrap().clone();
    Step {
        method: values.remove(0).as_str().unwrap().to_owned(),
        values,
    }
}

/// The original gives nothing back for a session it has no state of, where it gives `null` elsewhere.
fn look(
    telemetry: &SessionTelemetry,
    clock: &ManualClock,
    id: &str,
    event: &SessionEvent,
) -> Value {
    let events = telemetry.events_for_session(id);
    assert_eq!(telemetry.last_event(id).as_ref(), events.last());
    let mut seen = json!({
        "activity": telemetry.session_activity(id),
        "reason": telemetry.activity_reason(id),
        "workSerial": telemetry.work_serial(id),
        "held": telemetry.is_turn_held_by_background_work(id),
        "heldShells": telemetry.held_background_shell_ids(id),
        "openWork": telemetry.open_work(id),
        "toolCalls": telemetry.tool_call_count(id),
        "toolBreakdown": telemetry.tool_breakdown(id),
        "compactions": telemetry.compaction_count(id),
        "effort": telemetry.first_reported_effort(id),
        "transcriptPath": telemetry.reported_transcript_path(id),
        "planMode": telemetry.reported_plan_mode(id),
        "leftPlanMode": telemetry.had_left_plan_mode_by(id, clock.now_ms() - 1000.0),
        "hasAgentId": telemetry.has_agent_session_id(id),
        "readFromOutput": telemetry.is_activity_read_from_output(id),
        "pendingPullRequest": telemetry.has_pending_pull_request_command(id),
        "internal": telemetry.is_internal_agent_event(id, event),
        "events": events.len(),
        "snapshot": telemetry.activity_stats_snapshot(id),
        "activities": telemetry.activity_cache(),
        "reasons": telemetry.activity_reasons_cache(),
        "idleTimeoutMinutes": telemetry.idle_timeout_minutes(),
        "hasSweep": telemetry.has_agent_absence_sweep(),
    });
    let members = seen.as_object_mut().unwrap();
    for name in ["activity", "workSerial"] {
        if members[name].is_null() {
            members.shift_remove(name);
        }
    }
    seen
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct KnownWindow {
    model_id: String,
    context_window_size: Number,
}

fn perform(telemetry: &SessionTelemetry, world: &World, step: &Step) -> Value {
    let id = step
        .values
        .first()
        .and_then(Value::as_str)
        .unwrap_or_default();
    match step.method.as_str() {
        "initSession" => {
            let parser: Option<Parser> = step.argument(1);
            let parser = parser.map(|parser| Rc::new(parser) as Rc<dyn SessionParser>);
            telemetry.init_session(id, parser, step.argument(2));
        }
        "ingestEvents" => {
            let suppresses_pty: Option<bool> = step.argument(2);
            telemetry.ingest_events(id, step.argument(1), suppresses_pty.unwrap_or(true));
        }
        // The count is in the engine's own answers.
        "printed" => {
            telemetry.engine().state_or_new(id);
        }
        "look" => return look(telemetry, &world.clock, id, &step.argument(1)),
        "caches" => {
            return json!({ "events": telemetry.events_cache(), "usage": telemetry.usage_cache() });
        }
        "processStatusUpdate" => telemetry.process_status_update(id, step.argument(1)),
        "notifyPtyData" => telemetry.notify_pty_data(id),
        "notifyPtyIdle" => telemetry.notify_pty_idle(id),
        "notifyHookLines" => telemetry.notify_hook_lines(id),
        "notifyUserInterrupt" => telemetry.notify_user_interrupt(id),
        "forceActivity" => telemetry.force_activity(id, step.argument(1)),
        "setSessionUsage" => telemetry.set_session_usage(id, step.argument(1)),
        "hydrateKnownWindows" => {
            let entries: Vec<KnownWindow> = step.argument(0);
            let entries = entries.iter();
            telemetry.hydrate_known_windows(
                entries.map(|entry| (entry.model_id.as_str(), entry.context_window_size)),
            );
        }
        "setEarlierToolCallCount" => telemetry.set_earlier_tool_call_count(id, step.argument(1)),
        "restoreRunTotals" => {
            let breakdown: Vec<PerToolStat> = step.argument(1);
            telemetry.restore_run_totals(id, &breakdown, step.argument(2));
        }
        "seedModelIfUnreported" => telemetry.seed_model_if_unreported(id, step.argument(1)),
        "seedOccupancyIfUnknown" => telemetry.seed_occupancy_if_unknown(id, step.argument(1)),
        "getReportedShellOutputPath" => {
            return answer(telemetry.reported_shell_output_path(id, &step.text(1)));
        }
        "markBackgroundShellsAsServices" => {
            let shell_ids: Vec<String> = step.argument(1);
            return answer(telemetry.mark_background_shells_as_services(id, &shell_ids));
        }
        "markIdleAuthoritative" => telemetry.mark_idle_authoritative(id),
        "restartIdleClock" => return answer(telemetry.restart_idle_clock(id)),
        "noteLinkRestored" => telemetry.note_link_restored(step.argument::<Vec<String>>(0)),
        "noteSessionStartHooks" => {
            telemetry.note_session_start_hooks(id, &step.argument::<Vec<String>>(1));
        }
        "captureHookSessionIds" => {
            telemetry.capture_hook_session_ids(id, &step.argument::<Vec<String>>(1));
        }
        "notifyAgentSessionId" => {
            telemetry.notify_agent_session_id(id, &step.text(1), step.argument(2))
        }
        "notifyInferredAgentSessionId" => {
            telemetry.notify_inferred_agent_session_id(id, &step.text(1));
        }
        "takePendingPushedBranch" => return answer(telemetry.take_pending_pushed_branch(id)),
        "clearPendingPRCommand" => telemetry.clear_pending_pull_request_command(id),
        "suppressPty" => telemetry.suppress_pty(id),
        "emitSessionEnd" => telemetry.emit_session_end(id),
        "clearSessionTracking" => telemetry.clear_session_tracking(id),
        "removeSession" => telemetry.remove_session(id),
        "requestAgentAbsenceCheck" => telemetry.request_agent_absence_check(id),
        "cancelAgentAbsenceCheck" => telemetry.cancel_agent_absence_check(id),
        "setIdleTimeout" => telemetry.set_idle_timeout(step.argument(0)),
        "dispose" => telemetry.dispose(),
        other => panic!("{other}"),
    }
    Value::Null
}

#[test]
fn only_a_zero_turns_the_shell_watcher_off() {
    let watches =
        [None, Some(""), Some("1"), Some("false"), Some("0")].map(crate::watches_background_shells);
    assert_eq!(watches, [true, true, true, true, false]);
}

/// The engine's part of each case, which goes into the test and not out of it.
fn traces(fixture: &str) -> Vec<Value> {
    let file = format!("{}/fixtures/{fixture}.json", env!("CARGO_MANIFEST_DIR"));
    let recording: Value = serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap();
    let cases = recording["cases"].as_array().unwrap();
    cases
        .iter()
        .map(|case| case["output"]["trace"].clone())
        .collect()
}

/// Besides the answers, this proves that every kind of call was made at least once, and that
/// the telemetry was called again from inside its own calls.
#[test]
fn session_telemetry() {
    let mut kinds: HashMap<String, usize> = HashMap::new();
    let recordings = ["session-telemetry", "newer/session-telemetry"];
    let cases = recordings
        .into_iter()
        .flat_map(|recording| load(recording).into_iter().zip(traces(recording)));
    for (case, trace) in cases {
        let (clock, timers) = ManualClock::with_timers();
        let world = Rc::new(World {
            clock,
            facts: RefCell::default(),
            calls: RefCell::default(),
            telemetry: OnceCell::new(),
            is_in_step: Cell::default(),
            answers: RefCell::default(),
        });
        let watch = ShellWatch {
            probe: world.clone(),
            files: world.clone(),
            options: BgShellWatcherOptions::default(),
        };
        let parts = TelemetryParts {
            timers: timers.clone(),
            host: world.clone(),
            commands: Rc::new(Commands),
            shells: case.argument::<bool>(0).then_some(watch),
            debug_snapshots: Some(world.clone()),
        };
        let mut played = None;
        let telemetry = SessionTelemetry::new(parts, |host| {
            let trace = serde_json::from_value(trace.clone()).unwrap();
            let engine = ReplayedEngine::new(trace, timers.clone(), host);
            played = Some(engine.clone());
            engine
        });
        world.telemetry.set(Rc::downgrade(&telemetry)).unwrap();
        let steps: Vec<Value> = case.argument(1);
        let answers: Vec<Value> = steps
            .iter()
            .map(|step| {
                let step = step_of(step);
                let answer = match step.method.as_str() {
                    "advance" => {
                        world.clock.advance(&timers, step.argument(0));
                        Value::Null
                    }
                    "jump" => {
                        world.clock.jump(step.argument(0));
                        Value::Null
                    }
                    "set" => {
                        world
                            .facts
                            .borrow_mut()
                            .insert(step.text(0), step.argument(1));
                        Value::Null
                    }
                    _ => {
                        world.is_in_step.set(true);
                        let answer = perform(&telemetry, &world, &step);
                        world.is_in_step.set(false);
                        for (done, moved) in world.answers.take() {
                            done(moved);
                        }
                        answer
                    }
                };
                let calls = world.calls.take();
                for call in &calls {
                    *kinds
                        .entry(call[0].as_str().unwrap().to_owned())
                        .or_default() += 1;
                }
                json!([answer, calls])
            })
            .collect();
        case.assert_returns(&json!({ "answers": answers, "trace": trace }));
        played.unwrap().assert_all_played();
    }
    assert_eq!(kinds.len(), 21, "{kinds:?}");
}
