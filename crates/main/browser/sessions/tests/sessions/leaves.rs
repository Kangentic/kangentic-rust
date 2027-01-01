//! The small rules, against recordings of the original.

use kangentic_browser_cdp::DriveTier;
use kangentic_browser_sessions::cookies::loopback::is_loopback_host;
use kangentic_browser_sessions::drive::dev_server_error::{
    DevServerError, describe_dev_server_error, detect_dev_server_error,
};
use kangentic_browser_sessions::drive::drive_log::{DriveRecord, drive_line};
use kangentic_browser_sessions::drive::engine::browser_engine;
use kangentic_browser_sessions::host::machine_state::{CpuSpeedLimits, WakeClock};
use kangentic_browser_sessions::pane::sign_in_refusal::detect_embedded_sign_in_refusal;
use kangentic_browser_sessions::pane::terminal_keys::{TerminalKey, encode_terminal_key};
use kangentic_browser_sessions::pane::user_agent::strip_electron_token;
use kangentic_browser_sessions::registry::surface_reach::{
    NO_CALLER_BROWSER_DETAIL, caller_may_reach_surface, foreign_surface_detail,
    surface_is_listed_for,
};
use kangentic_shared_domain::browser::resolve_browser_automation_config;
use kangentic_shared_types::AppConfigBrowserAutomation;
use serde::Deserialize;
use serde_json::json;

use crate::cases;
use crate::fakes::{Answer, World};

#[test]
fn fills_in_the_automation_settings() {
    for case in cases("automation-config") {
        let stored = case
            .raw_argument(0)
            .filter(|stored| stored.get("$js").is_none())
            .map(|_| case.argument::<AppConfigBrowserAutomation>(0));
        case.assert_returns(&resolve_browser_automation_config(stored.as_ref()));
    }
    for case in cases("automation-config-unreadable") {
        case.assert_returns(&resolve_browser_automation_config(None));
    }
}

#[test]
fn names_the_engine() {
    for case in cases("browser-engine") {
        let chromium = case.argument::<Option<String>>(0);
        let electron = case.argument::<Option<String>>(1);
        case.assert_returns(&browser_engine(chromium.as_deref(), electron.as_deref()));
    }
}

#[test]
fn takes_the_electron_token_out() {
    for case in cases("strip-electron-token") {
        case.assert_returns(&strip_electron_token(&case.argument::<String>(0)));
    }
}

#[test]
fn puts_the_speed_limit_in_a_step() {
    for case in cases("cpu-speed-limit") {
        let limits = CpuSpeedLimits::default();
        let mut buckets = vec![limits.bucket()];
        for index in 0.. {
            if case.raw_argument(index).is_none() {
                break;
            }
            limits.note(case.argument::<Option<f64>>(index));
            buckets.push(limits.bucket());
        }
        case.assert_returns(&buckets);
    }
    let limits = CpuSpeedLimits::default();
    for unreadable in [f64::NAN, f64::INFINITY] {
        limits.note(Some(62.0));
        limits.note(Some(unreadable));
        assert_eq!(
            limits.bucket(),
            kangentic_browser_cdp::CpuSpeedLimit::Unknown
        );
    }
}

#[test]
fn says_how_long_ago_the_computer_woke() {
    for case in cases("since-wake") {
        let clock = WakeClock::default();
        for wake in case.argument::<Vec<i64>>(0) {
            clock.note_wake(wake);
        }
        let since = clock.since_wake(case.argument::<i64>(1));
        case.assert_returns(&since);
        case.assert_returns(&since.as_str());
    }
}

#[test]
fn describes_a_broken_build() {
    for case in cases("describe-dev-server-error") {
        case.assert_returns(&describe_dev_server_error(
            &case.argument::<DevServerError>(0),
        ));
    }
}

#[tokio::test(start_paused = true)]
async fn sees_a_broken_build_on_the_page() {
    let (guest, page) = World::new().page("http://localhost/");
    assert!(guest.driver.attach());
    let vite = json!({ "kind": "vite", "message": "Unexpected token", "file": null });
    let next = json!({ "kind": "next", "message": "The overlay is showing.", "file": null });
    for overlay in [vite, next] {
        page.answer(
            "Runtime.evaluate",
            Answer::Value(json!({ "result": { "value": overlay } })),
        );
        let error = detect_dev_server_error(&guest.driver).await;
        assert_eq!(json!(error), overlay);
    }
    for nothing in [
        Answer::Value(json!({ "result": { "value": null } })),
        Answer::Refuse("Cannot find context with specified id"),
    ] {
        page.answer("Runtime.evaluate", nothing);
        assert_eq!(detect_dev_server_error(&guest.driver).await, None);
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecordedDrive {
    capability: DriveTier,
    #[serde(default)]
    caller_session_id: serde_json::Value,
    resolved_handle: String,
    web_contents_id: u32,
    queue_depth_at_entry: usize,
    waited_ms: i64,
    duration_ms: i64,
    outcome: String,
}

#[test]
fn logs_a_drive_and_warns_of_a_crowd() {
    for case in cases("drive-line") {
        let drive = case.argument::<RecordedDrive>(0);
        let (is_warning, line) = drive_line(&DriveRecord {
            capability: drive.capability,
            caller_session_id: drive.caller_session_id.as_str(),
            handle: &drive.resolved_handle,
            guest: drive.web_contents_id,
            queue_depth_at_entry: drive.queue_depth_at_entry,
            waited_ms: drive.waited_ms,
            duration_ms: drive.duration_ms,
            outcome: &drive.outcome,
        });
        case.assert_returns(&json!([{"warning": is_warning, "line": line}]));
    }
}

#[test]
fn hears_a_provider_refuse_the_sign_in() {
    for case in cases("embedded-sign-in-refusal") {
        let refusal = detect_embedded_sign_in_refusal(
            &case.argument::<String>(0),
            &case.argument::<String>(1),
        );
        case.assert_returns(&refusal);
    }
}

#[test]
fn knows_this_computer_by_name() {
    for case in cases("is-loopback-host") {
        case.assert_returns(&is_loopback_host(&case.argument::<String>(0)));
    }
}

#[test]
fn keeps_a_design_agent_and_the_task_apart() {
    for case in cases("no-caller-detail") {
        case.assert_returns(&NO_CALLER_BROWSER_DETAIL);
    }
    for case in cases("surface-reach") {
        let caller = case.argument::<Option<String>>(0);
        let caller = caller.as_deref();
        let owner = case.argument::<String>(1);
        case.assert_returns(&json!({
            "mayReach": caller_may_reach_surface(caller, &owner),
            "isListed": surface_is_listed_for(caller, &owner),
            "detail": foreign_surface_detail(caller),
        }));
    }
}

#[test]
fn encodes_a_key_for_a_terminal() {
    for case in cases("encode-terminal-key") {
        case.assert_returns(&encode_terminal_key(&case.argument::<TerminalKey>(0)));
    }
}
