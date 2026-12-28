//! Crash dumps and the reports made of them, against recordings of the original.
#![expect(clippy::unwrap_used, reason = "the helpers here run only in tests")]

mod common;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use common::cases;
use kangentic_analytics::analytics::event::ErrorEvent;
use kangentic_analytics::analytics::minidump::{
    MinidumpError, MinidumpIdentity, read_minidump_identity,
};
use kangentic_analytics::analytics::native_crash::{
    ARTIFACT_VIEWER_CRASH_FINGERPRINT_PREFIX, ARTIFACT_VIEWER_CRASH_MESSAGE,
    BROWSER_GUEST_CRASH_FINGERPRINT_PREFIX, BROWSER_GUEST_CRASH_MESSAGE, FOREIGN_CRASH_FINGERPRINT,
    FOREIGN_CRASH_MESSAGE, NativeCrashContext, NativeCrashOwner, QUIT_BEGUN_CRASH_FINGERPRINT,
    correct_native_crash_event, is_guest_page_crash_event, restore_own_renderer_process_tag,
    to_guest_page_crash_warning,
};
use kangentic_analytics::analytics::run_uptime::{PreviousRun, QuitBy, RunExit};
use kangentic_port_fixtures::Case;
use kangentic_shared_types::Number;
use serde_json::{Map, Value, json};

/// The original's `HARD_SHUTDOWN_DEADLINE_MS`, which the recording checks.
const DEADLINE: i64 = 6000;

#[test]
fn constants() {
    cases("native-crash-constants")[0].assert_returns(&json!({
        "deadline": DEADLINE,
        "foreign": [FOREIGN_CRASH_MESSAGE, FOREIGN_CRASH_FINGERPRINT[0]],
        "quit": QUIT_BEGUN_CRASH_FINGERPRINT,
        "guest": [BROWSER_GUEST_CRASH_MESSAGE, BROWSER_GUEST_CRASH_FINGERPRINT_PREFIX],
        "viewer": [ARTIFACT_VIEWER_CRASH_MESSAGE, ARTIFACT_VIEWER_CRASH_FINGERPRINT_PREFIX],
    }));
}

/// A recording leaves out the zeros a dump ends on.
fn dump(packed: &Value) -> Vec<u8> {
    let mut dump = STANDARD.decode(packed["start"].as_str().unwrap()).unwrap();
    dump.resize(
        usize::try_from(packed["length"].as_u64().unwrap()).unwrap(),
        0,
    );
    dump
}

fn as_recorded(identity: &Result<MinidumpIdentity, MinidumpError>) -> Value {
    let identity = match identity {
        Ok(identity) => identity,
        Err(error) => return json!({ "ok": false, "reason": error.to_string() }),
    };
    let annotations: Map<String, Value> = identity
        .annotations
        .iter()
        .map(|(name, value)| (name.clone(), json!(value)))
        .collect();
    let mut recorded = json!({
        "ok": true,
        "moduleNames": identity.module_names,
        "mainModule": identity.main_module(),
        "annotations": annotations,
        "crashTime": identity.crashed_at.map(|at| {
            let time = jiff::Timestamp::from_millisecond(at).unwrap();
            time.strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
        }),
    });
    // The original leaves out what is `undefined`.
    recorded
        .as_object_mut()
        .unwrap()
        .retain(|_, value| !value.is_null());
    recorded
}

#[test]
fn dumps() {
    for case in cases("read-minidump-identity") {
        let identity = read_minidump_identity(&dump(&case.argument(0)));
        case.assert_returns(&as_recorded(&identity));
    }
}

fn context(recorded: &Value) -> NativeCrashContext {
    let text = |value: &Value| value.as_str().unwrap().to_owned();
    let previous_run = recorded["previousRun"].as_object().map(|run| PreviousRun {
        uptime_seconds: Number::new(run["uptimeSeconds"].as_f64().unwrap()),
        exit: RunExit::from_text(run["exit"].as_str().unwrap()).unwrap(),
        last_alive_at: run["lastAliveAt"].as_str().map(str::to_owned),
        quit_by: run
            .get("quitBy")
            .and_then(Value::as_str)
            .and_then(QuitBy::from_text),
    });
    NativeCrashContext {
        install_root: text(&recorded["installRoot"]),
        app_executable_name: text(&recorded["appExecutableName"]),
        app_version: text(&recorded["appVersion"]),
        case_insensitive_paths: recorded["caseInsensitivePaths"].as_bool().unwrap(),
        previous_run,
        shutting_down: recorded["shuttingDown"].as_bool().unwrap(),
        hard_shutdown_deadline_ms: DEADLINE,
    }
}

fn event(case: &Case) -> ErrorEvent {
    let mut event: ErrorEvent = case.argument(0);
    event.retain(|_, value| !value.is_null());
    event
}

#[test]
fn corrected_reports() {
    for case in cases("correct-native-crash-event") {
        let mut event = event(&case);
        let identity = read_minidump_identity(&dump(&case.argument(1)));
        let context = context(&case.argument(2));
        let action = match correct_native_crash_event(&mut event, identity.as_ref(), &context) {
            NativeCrashOwner::Foreign => "foreign",
            NativeCrashOwner::Ours => "keep",
        };
        case.assert_returns(&json!({ "action": action, "event": event }));
    }
}

#[test]
fn pages_that_are_not_the_apps() {
    for case in cases("is-guest-page-crash-event") {
        case.assert_returns(&is_guest_page_crash_event(&event(&case)));
    }
    for case in cases("restore-own-renderer-process-tag") {
        let mut event = event(&case);
        restore_own_renderer_process_tag(&mut event);
        case.assert_returns(&event);
    }
    for case in cases("guest-page-crash-warning") {
        let mut event = event(&case);
        to_guest_page_crash_warning(&mut event);
        case.assert_returns(&event);
    }
}
