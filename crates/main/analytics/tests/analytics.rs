//! The use counts and the run's state, against recordings of the original.

use crate::common;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{FakeClock, MemoryFiles, START, cases, run_uptime, steps};
use kangentic_analytics::analytics::client::{
    self, Analytics, AnalyticsEnvironment, AppFacts, sanitize_error_message, should_emit_heartbeat,
};
use kangentic_analytics::analytics::client_id::{self, derive_client_id, resolve_client_id};
use kangentic_analytics::analytics::crash_notice::{
    self, CrashNoticeHolder, crash_notice_from_sent_event,
};
use kangentic_analytics::analytics::focus_clock::FocusClock;
use kangentic_analytics::analytics::machine_id::{
    MachineFacts, ProgramOutput, linux_machine_id_source, parse_mac_platform_uuid,
    parse_windows_machine_guid, read_hashed_machine_id,
};
use kangentic_analytics::analytics::os_props::{
    LinuxRelease, SystemVersion, build_operating_system_props, mac_product_version,
    parse_os_release, read_operating_system_props,
};
use kangentic_analytics::analytics::renderer_classification::RendererClassification;
use kangentic_analytics::analytics::reportable_module::{module_basename, reportable_module_name};
use kangentic_analytics::analytics::run_state::{
    AppNapActivityState, MachineReadings, RunState, RunStateSource, Unreadable, WindowReading,
};
use kangentic_analytics::analytics::run_uptime::{
    self, QuitBy, RecordedExit, bucket_uptime_seconds,
};
use kangentic_analytics::analytics::umami::{
    self, PropValue, UmamiClient, UmamiContext, UmamiProps, UmamiRequest, UsageTransport,
    build_umami_payload, build_umami_user_agent, hour_key, needs_page_view, resolve_umami_url,
};
use kangentic_analytics::analytics::usage::{
    AnalyticsFeature, BackgroundFlagWriter, FlagWriter, OnboardingMilestone, UsageAnalytics,
    UsageEvents, bucket_task_count,
};
use kangentic_analytics::outside::{BoxError, Clock, Files, Platform};
use kangentic_shared_types::Number;
use serde_json::{Value, json};
use uuid::Uuid;

fn platform(name: &str) -> Platform {
    match name {
        "win32" => Platform::Windows,
        "darwin" => Platform::MacOs,
        "linux" => Platform::Linux,
        other => panic!("no platform {other}"),
    }
}

fn props(value: &Value) -> Option<UmamiProps> {
    let members = value.as_object()?.iter();
    let read = |value: &Value| match value {
        Value::String(text) => PropValue::from(text.as_str()),
        Value::Bool(on) => PropValue::from(*on),
        number => PropValue::from(Number::new(number.as_f64().unwrap())),
    };
    Some(
        members
            .map(|(name, value)| (name.clone(), read(value)))
            .collect(),
    )
}

#[test]
fn constants() {
    let names = |all: Vec<&str>| Value::from(all);
    cases("analytics-constants")[0].assert_returns(&json!({
        "heartbeat": client::HEARTBEAT_INTERVAL_MS,
        "stringLength": client::MAX_ANALYTICS_STRING_LENGTH,
        "clientIdLength": client_id::CLIENT_ID_LENGTH,
        "reloadArm": crash_notice::WINDOW_RELOAD_ARM_MS,
        "checkpoint": run_uptime::RUN_UPTIME_CHECKPOINT_INTERVAL_MS,
        "website": umami::UMAMI_DESKTOP_WEBSITE_ID,
        "url": umami::UMAMI_DEFAULT_URL,
        "host": umami::UMAMI_DESKTOP_HOSTNAME,
        "queue": umami::UMAMI_QUEUE_LIMIT,
        "milestones": names(OnboardingMilestone::ALL.iter().map(|step| step.as_str()).collect()),
    }));
    let features = AnalyticsFeature::ALL.iter().map(|feature| feature.as_str());
    cases("newer/analytics-features")[0].assert_returns(&names(features.collect()));
}

#[test]
fn plain_functions() {
    for case in cases("should-emit-heartbeat") {
        let counts: Value = case.argument(0);
        let active = usize::try_from(counts["active"].as_u64().unwrap()).unwrap();
        case.assert_returns(&should_emit_heartbeat(active));
    }
    for case in cases("sanitize-error-message") {
        case.assert_returns(&sanitize_error_message(&case.argument::<String>(0)));
    }
    for case in cases("derive-client-id") {
        case.assert_returns(&derive_client_id(
            &case.argument::<String>(0),
            &case.argument::<String>(1),
        ));
    }
    for case in cases("parse-windows-machine-guid") {
        case.assert_result(&parse_windows_machine_guid(&case.argument::<String>(0)));
    }
    for case in cases("parse-mac-platform-uuid") {
        case.assert_result(&parse_mac_platform_uuid(&case.argument::<String>(0)));
    }
    for case in cases("linux-machine-id-source") {
        let contents: Vec<Option<String>> = case.argument(0);
        case.assert_returns(&linux_machine_id_source(
            &contents,
            &case.argument::<String>(1),
        ));
    }
    for case in cases("run-uptime-bucket") {
        case.assert_returns(&bucket_uptime_seconds(case.argument(0)));
    }
    for case in cases("bucket-task-count") {
        case.assert_returns(&bucket_task_count(case.argument(0)));
    }
    for case in cases("known-analytics-feature") {
        case.assert_returns(&AnalyticsFeature::from_text(&case.argument::<String>(0)).is_some());
    }
}

#[test]
fn system_names() {
    for case in cases("parse-os-release") {
        case.assert_returns(&parse_os_release(&case.argument::<String>(0)));
    }
    for case in cases("mac-product-version") {
        case.assert_returns(&mac_product_version(&case.argument::<String>(0)));
    }
    for case in cases("operating-system-props") {
        let release: Value = case.argument(3);
        let text = |name: &str| release[name].as_str().map(str::to_owned);
        let release = LinuxRelease {
            name: text("name"),
            version_id: text("versionId"),
        };
        case.assert_returns(&build_operating_system_props(
            platform(&case.argument::<String>(0)),
            &case.argument::<String>(1),
            &case.argument::<String>(2),
            release,
        ));
    }
}

#[test]
fn module_names() {
    for case in cases("module-basename") {
        case.assert_returns(&module_basename(&case.argument::<String>(0)));
    }
    for case in cases("reportable-module-name") {
        let path: Option<String> = case.argument(0);
        case.assert_returns(&reportable_module_name(path.as_deref()));
    }
}

#[test]
fn renderer_names() {
    for case in cases("renderer-name") {
        let renderers = RendererClassification::default();
        for step in steps(&case, 0) {
            let id = u32::try_from(step.number(1)).unwrap();
            match step.name() {
                "guest" => renderers.mark_browser_guest(id),
                _ => renderers.mark_artifact_viewer(id),
            }
        }
        let id = case.argument::<Value>(1).as_u64();
        let page_type = case.argument::<String>(2);
        let name = renderers.renderer_name(
            id.map(|id| u32::try_from(id).unwrap()),
            Some(page_type.as_str()).filter(|page_type| *page_type != "throws"),
        );
        case.assert_returns(&name);
    }
}

fn run_uptime_steps(files: &Arc<MemoryFiles>, steps: &[common::Step]) -> Vec<Value> {
    let record = Path::new("/data/analytics-run.json");
    let quit_by = Arc::new(Mutex::new(QuitBy::User));
    let mut runs = run_uptime(files, Arc::clone(&quit_by));
    let mut answers = Vec::new();
    for step in steps {
        let mut answer = Value::Null;
        match step.name() {
            "init" => {
                let path = step.value(2).as_str().map_or(record, Path::new);
                runs.init(path, START + step.number(1));
            }
            "checkpoint" => runs.checkpoint(START + step.number(1)),
            "exit" => {
                let kind = RecordedExit::from_text(step.text(2)).unwrap();
                runs.record_exit(kind, START + step.number(1));
            }
            "quit-by" => {
                // As noteQuitBy does, where the first one noted stands.
                let mut noted = quit_by.lock().unwrap();
                if *noted == QuitBy::User {
                    *noted = QuitBy::from_text(step.text(1)).unwrap();
                }
            }
            "restart" => runs = run_uptime(files, Arc::clone(&quit_by)),
            "peek" => answer = json!(runs.peek_previous_run(record)),
            "bucket" => answer = json!(runs.current_bucket(START + step.number(1))),
            _ => {
                answer = json!({
                    "props": runs.previous_run_launch_props(),
                    "lastAliveAt": runs.previous_run_last_alive_at(),
                    "line": runs.previous_run_log_line(),
                });
            }
        }
        answers.push(answer);
    }
    answers
}

#[test]
fn run_uptime_record() {
    for case in cases("run-uptime") {
        let files = MemoryFiles::with(case.files());
        case.assert_returns(&run_uptime_steps(&files, &steps(&case, 0)));
        case.assert_files(&files.all());
    }
    for case in cases("run-uptime-records") {
        let files = MemoryFiles::with(case.files());
        let steps = [json!(["peek"]), json!(["init", 0]), json!(["previous"])];
        let steps = steps.map(common::Step::new);
        case.assert_returns(&run_uptime_steps(&files, &steps));
        case.assert_files(&files.all());
    }
}

/// When the atomic write fails, the record is written straight to the file.
#[test]
fn run_uptime_falls_back_to_a_plain_write() {
    let files = MemoryFiles::with(&[("/data/other.txt".to_owned(), String::new())].into());
    let runs = run_uptime::RunUptime::new(
        Arc::clone(&files) as Arc<dyn Files>,
        Box::new(|_, _| Err(std::io::ErrorKind::PermissionDenied.into())),
        Box::new(|| QuitBy::Update),
    );
    let path = Path::new("/data/run.json");
    runs.init(path, START);
    runs.record_exit(RecordedExit::Clean, START + 1_500);
    assert_eq!(
        files.all()["/data/run.json"],
        "{\n  \"uptimeSeconds\": 2,\n  \"exit\": \"clean\",\n  \"at\": \"2026-01-01T23:30:01.500Z\",\n  \"quitBy\": \"update\"\n}\n"
    );
}

struct FakeWindow {
    window: Value,
    focused: Value,
}

impl RunStateSource for FakeWindow {
    fn main_window(&self) -> Result<Option<WindowReading>, Unreadable> {
        let is = |name: &str| self.window[name].as_bool().unwrap();
        match &self.window {
            Value::Null => Ok(None),
            Value::Object(_) => Ok(Some(WindowReading {
                is_destroyed: is("destroyed"),
                is_minimized: is("minimized"),
                is_visible: is("visible"),
            })),
            _ => Err(Unreadable),
        }
    }

    fn app_focused(&self) -> Result<bool, Unreadable> {
        self.focused.as_bool().ok_or(Unreadable)
    }
}

/// Stands in for browser-sessions' two clocks, with the readings the recorded steps lead to.
#[derive(Clone, Default)]
struct FakeMachine(Arc<Mutex<(bool, bool)>>);

impl MachineReadings for FakeMachine {
    fn since_wake_bucket(&self, _now: i64) -> String {
        let woke = self.0.lock().unwrap().0;
        if woke { "under_30s" } else { "none" }.to_owned()
    }

    fn cpu_speed_limit_bucket(&self) -> String {
        let limited = self.0.lock().unwrap().1;
        if limited { "50-74" } else { "unknown" }.to_owned()
    }
}

#[test]
fn run_state_tags() {
    for case in cases("run-state") {
        let files = MemoryFiles::with(case.files());
        let runs = run_uptime(&files, Arc::new(Mutex::new(QuitBy::User)));
        let machine = FakeMachine::default();
        let state = RunState::new(
            Arc::new(FocusClock::default()),
            Arc::clone(&runs),
            Box::new(machine.clone()),
        );
        let mut answers = Vec::new();
        for step in steps(&case, 0) {
            match step.name() {
                "wake" => machine.0.lock().unwrap().0 = true,
                "cpu" => machine.0.lock().unwrap().1 = true,
                "started" => runs.init(Path::new("/data/run.json"), START + step.number(1)),
                "blur" => state.focus.note_blur(START + step.number(1)),
                "focus" => state.focus.note_focus(START + step.number(1)),
                "source" => state.set_source(Some(Arc::new(FakeWindow {
                    window: step.value(1).clone(),
                    focused: step.value(2).clone(),
                }))),
                "no-source" => state.set_source(None),
                "nap" => {
                    let word = AppNapActivityState::from_text(step.text(1)).ok_or(Unreadable);
                    state.set_app_nap_source(Some(Arc::new(move || word)));
                }
                "no-nap" => state.set_app_nap_source(None),
                "nap-failed" => state.note_app_nap_process_failure(),
                "thermal" => {
                    let word = step.text(1).to_owned();
                    let read = move || {
                        if word == "throws" {
                            Err(Unreadable)
                        } else {
                            Ok(word.clone())
                        }
                    };
                    state.register_thermal_source(Arc::new(read), platform(step.text(2)));
                }
                "tags" => answers.push(json!(state.tags(START))),
                "unfocused-since" => {
                    answers.push(json!(state.unfocused_since(START + step.number(1))))
                }
                "last-blur" => answers.push(json!(state.focus.last_blur_at())),
                other => panic!("no step {other}"),
            }
        }
        case.assert_returns(&answers);
    }
}

fn status_code(response: &Value) -> Option<u16> {
    u16::try_from(response.get("statusCode")?.as_u64()?).ok()
}

#[test]
fn crash_notices() {
    for case in cases("crash-notice") {
        let state: Value = case.argument(2);
        let notice = crash_notice_from_sent_event(
            &case.argument(0),
            status_code(&case.argument(1)),
            state["windowReloadPending"].as_bool().unwrap(),
        );
        case.assert_returns(&notice);
    }
    for case in cases("crash-notice-holder") {
        let clock = FakeClock::at(START);
        let holder = CrashNoticeHolder::new(Arc::clone(&clock) as Arc<dyn Clock>);
        let waiting = Arc::new(Mutex::new(0));
        let counter = Arc::clone(&waiting);
        holder.set_on_waiting(Arc::new(move || *counter.lock().unwrap() += 1));
        let answers: Vec<Value> = steps(&case, 0)
            .iter()
            .map(|step| {
                let mut taken = None;
                match step.name() {
                    "arm" => holder.arm_window_reload(),
                    "wait" => clock.wait(step.number(1)),
                    "sent" => holder.on_sent_event(
                        step.value(1).as_object().unwrap(),
                        status_code(step.value(2)),
                    ),
                    _ => taken = holder.take(),
                }
                json!({ "waiting": *waiting.lock().unwrap(), "taken": taken })
            })
            .collect();
        case.assert_returns(&answers);
    }
}

#[test]
fn umami_messages() {
    for case in cases("resolve-umami-url") {
        let environment: Value = case.argument(0);
        case.assert_returns(&resolve_umami_url(
            environment["KANGENTIC_UMAMI_URL"].as_str(),
        ));
    }
    for case in cases("umami-user-agent") {
        case.assert_returns(&build_umami_user_agent(
            platform(&case.argument::<String>(0)),
            &case.argument::<String>(1),
            &case.argument::<String>(2),
        ));
    }
    for case in cases("umami-payload") {
        let context: Value = case.argument(0);
        let text = |name: &str| context[name].as_str().unwrap().to_owned();
        let context = UmamiContext {
            client_id: text("clientId"),
            version: text("version"),
            language: text("language"),
        };
        let name: Option<String> = case.argument(1);
        case.assert_returns(&build_umami_payload(
            &context,
            name.as_deref(),
            props(&case.argument(2)).as_ref(),
        ));
    }
    for case in cases("umami-hour") {
        let moment: jiff::Timestamp = case.argument::<String>(0).parse().unwrap();
        let moment = moment.as_millisecond();
        let last: Option<String> = case.argument(1);
        case.assert_returns(
            &json!({ "key": hour_key(moment), "needed": needs_page_view(last.as_deref(), moment) }),
        );
    }
}

#[test]
fn umami_client() {
    for case in cases("umami-client") {
        let clock = FakeClock::at(START);
        let sent = Arc::new(Mutex::new(Vec::new()));
        let bodies = Arc::clone(&sent);
        let send = Box::new(move |body| bodies.lock().unwrap().push(json!(body)));
        let limit = case.argument::<Option<usize>>(0);
        let limit = limit.unwrap_or(umami::UMAMI_QUEUE_LIMIT);
        let client =
            UmamiClient::with_queue_limit(send, Arc::clone(&clock) as Arc<dyn Clock>, limit);
        for step in steps(&case, 1) {
            match step.name() {
                "track" => client.track(step.text(1), props(step.value(2))),
                "track-many" => {
                    for index in 0..step.number(1) {
                        client.track(&format!("event_{index}"), None);
                    }
                }
                "start" => client.start(UmamiContext {
                    client_id: step.text(1).to_owned(),
                    version: "0.74.0".to_owned(),
                    language: "en-US".to_owned(),
                }),
                _ => clock.wait(step.number(1)),
            }
        }
        case.assert_returns(&*sent.lock().unwrap());
    }
}

/// Keeps what would be sent.
#[derive(Default)]
struct RecordingTransport(Mutex<Vec<UmamiRequest>>);

impl RecordingTransport {
    fn payloads(&self) -> Vec<Value> {
        let requests = self.0.lock().unwrap();
        let bodies = requests
            .iter()
            .map(|request| serde_json::from_str::<Value>(&request.body).unwrap());
        bodies.map(|body| body["payload"].clone()).collect()
    }

    /// The events as the recordings hold them: `[name, props]`.
    fn events(&self) -> Vec<Value> {
        let payloads = self.payloads().into_iter();
        payloads
            .filter(|payload| payload.get("name").is_some())
            .map(|payload| match payload.get("data") {
                Some(data) => json!([payload["name"], data]),
                None => json!([payload["name"]]),
            })
            .collect()
    }
}

impl UsageTransport for RecordingTransport {
    fn post(&self, request: UmamiRequest) {
        self.0.lock().unwrap().push(request);
    }
}

fn app_facts(locale: &str) -> AppFacts {
    AppFacts {
        platform: Platform::Windows,
        arch: "x64".to_owned(),
        chrome_version: None,
        version: "0.74.0".to_owned(),
        locale: locale.to_owned(),
    }
}

fn analytics(environment: AnalyticsEnvironment) -> (Arc<Analytics>, Arc<RecordingTransport>) {
    let transport = Arc::new(RecordingTransport::default());
    let analytics = Analytics::new(
        environment,
        FakeClock::at(START),
        Arc::clone(&transport) as Arc<dyn UsageTransport>,
    );
    (Arc::new(analytics), transport)
}

fn telemetry(value: Option<&str>, on_by_default: bool) -> AnalyticsEnvironment {
    AnalyticsEnvironment {
        telemetry: value.map(str::to_owned),
        umami_url: Some("http://127.0.0.1:1/".to_owned()),
        on_by_default,
    }
}

/// Writes at once, which leaves the same file as the original's queue does.
struct DirectWriter(Arc<MemoryFiles>);

impl FlagWriter for DirectWriter {
    fn write(&self, path: PathBuf, text: String) {
        let _ = self.0.write(&path, &text);
    }
}

/// Keeps the events as the recordings hold them: `[name, props]`.
struct RecordingEvents {
    client_id: Option<String>,
    events: Mutex<Vec<Value>>,
}

impl UsageEvents for RecordingEvents {
    fn track_event(&self, name: &str, props: Option<UmamiProps>) {
        let event = props.map_or_else(|| json!([name]), |props| json!([name, props]));
        self.events.lock().unwrap().push(event);
    }

    fn client_id(&self) -> Option<String> {
        self.client_id.clone()
    }
}

#[test]
fn usage() {
    let recordings = cases("usage")
        .into_iter()
        .chain(cases("usage-with-client-id"))
        .chain(cases("newer/usage"));
    for case in recordings {
        let events = Arc::new(RecordingEvents {
            client_id: case.argument(0),
            events: Mutex::default(),
        });
        let clock = FakeClock::at(START);
        let files = MemoryFiles::with(case.files());
        let usage = UsageAnalytics::new(
            Arc::clone(&events) as Arc<dyn UsageEvents>,
            Arc::clone(&clock) as Arc<dyn Clock>,
            Arc::clone(&files) as Arc<dyn Files>,
            Box::new(DirectWriter(Arc::clone(&files))),
        );
        let mut answers = Vec::new();
        for step in steps(&case, 1) {
            match step.name() {
                "init" => usage.init(Path::new("/data/analytics-usage.json")),
                "feature" => {
                    usage.track_feature_used(AnalyticsFeature::from_text(step.text(1)).unwrap());
                }
                "milestone" => {
                    usage.track_milestone(OnboardingMilestone::from_text(step.text(1)).unwrap());
                }
                "update" => {
                    let trigger = step.value(3).as_str().unwrap_or("unknown").to_owned();
                    let existed = step.value(2).as_bool().unwrap();
                    usage.track_update_outcome(step.text(1), existed, &trigger);
                }
                "domain" => answers.push(json!(usage.claim_artifact_domain_report(step.text(1)))),
                "domains" => {
                    for index in 0..step.number(1) {
                        usage.claim_artifact_domain_report(&format!("d{index}.example"));
                    }
                }
                "first-run" => answers.push(json!(usage.first_run_after_update())),
                _ => clock.wait(step.number(1)),
            }
        }
        let events = events.events.lock().unwrap().clone();
        case.assert_returns(&json!({ "events": events, "answers": answers }));
        case.assert_files(&files.all());
    }
}

#[test]
fn counting_waits_for_the_client_id_and_the_app() {
    let (analytics, transport) = analytics(telemetry(None, true));
    analytics.track_event("before_init", None);
    analytics.init();
    analytics.track_event("early", None);
    analytics.set_client_id("id-1");
    assert_eq!(analytics.client_id().as_deref(), Some("id-1"));
    assert!(transport.events().is_empty());
    analytics.app_ready(app_facts(""));
    // The first id is the one that sends.
    analytics.set_client_id("id-2");
    analytics.track_event("late", None);
    assert_eq!(transport.events(), [json!(["early"]), json!(["late"])]);
    let payloads = transport.payloads();
    assert_eq!(payloads[0]["language"], "en-US");
    assert!(payloads.iter().all(|payload| payload["id"] == "id-1"));
    let request = transport.0.lock().unwrap()[0].clone();
    assert_eq!(
        (request.method, request.url.as_str()),
        ("POST", "http://127.0.0.1:1/api/send")
    );
    assert_eq!(
        request.headers[0],
        ("Content-Type", "application/json".to_owned())
    );
    assert!(request.headers[1].1.contains("Chrome/0 Safari"));
}

#[test]
fn counting_is_off_unless_the_environment_or_the_build_turns_it_on() {
    for (value, is_release, is_on) in [
        (None, false, false),
        (None, true, true),
        (Some("0"), true, false),
        (Some("false"), true, false),
        (Some("1"), false, true),
        (Some("true"), false, true),
        (Some("yes"), false, false),
        (Some(""), true, true),
    ] {
        let (analytics, transport) = analytics(telemetry(value, is_release));
        analytics.init();
        analytics.app_ready(app_facts("de"));
        analytics.set_client_id("id");
        analytics.track_event("event", None);
        assert_eq!(
            !transport.events().is_empty(),
            is_on,
            "{value:?}, a release: {is_release}"
        );
    }
}

#[test]
fn settings_snapshot() {
    use kangentic_analytics::analytics::settings_snapshot::{
        MAX_ANALYTICS_PROPERTY_KEY_LENGTH, SETTINGS_SNAPSHOT_ALLOWLIST, SNAPSHOT_OTHER,
        SettingKind, bucket_concurrent_sessions, bucket_deviation_count,
        bucket_idle_timeout_minutes, build_settings_snapshot, track_settings_snapshot,
    };

    let entries: Vec<Value> = SETTINGS_SNAPSHOT_ALLOWLIST
        .iter()
        .map(|setting| {
            assert!(setting.key.len() <= MAX_ANALYTICS_PROPERTY_KEY_LENGTH);
            let (kind, choices) = match setting.kind {
                SettingKind::Boolean => ("boolean", None),
                SettingKind::Choice(choices) => ("enum", Some(choices)),
                SettingKind::Number(_) => ("number", None),
                SettingKind::Language => ("pattern", None),
            };
            // 16 agents at once by default, and 8 in 0.74.0.
            let default = match setting.id {
                "agent.maxConcurrentSessions" => {
                    assert_eq!(setting.default, 16);
                    json!(8)
                }
                _ => setting.default.clone(),
            };
            json!([setting.id, setting.key, kind, default, choices])
        })
        .collect();
    cases("settings-snapshot-allowlist")[0].assert_returns(&json!({
        "other": SNAPSHOT_OTHER,
        "longest": MAX_ANALYTICS_PROPERTY_KEY_LENGTH,
        "entries": entries,
    }));
    for case in cases("settings-snapshot-buckets") {
        let value: u32 = case.argument(0);
        case.assert_returns(&[
            bucket_concurrent_sessions(f64::from(value)),
            bucket_idle_timeout_minutes(f64::from(value)),
            bucket_deviation_count(value as usize),
        ]);
    }
    for case in cases("build-settings-snapshot") {
        let mut settings: Value = case.argument(0);
        // Who has the default is not counted, so the old default stands for the new one here.
        if let Some(limit) = settings.pointer_mut("/agent/maxConcurrentSessions")
            && *limit == 8
        {
            *limit = json!(16);
        }
        case.assert_returns(&build_settings_snapshot(&settings, false));
    }
    let chosen = json!({ "agent": { "maxConcurrentSessions": 8 } });
    let snapshot = json!(build_settings_snapshot(&chosen, false));
    assert_eq!(snapshot["agent.maxConcurrentSessions"], "8");

    let (analytics, transport) = analytics(telemetry(None, true));
    analytics.init();
    analytics.set_client_id("client");
    analytics.app_ready(app_facts("en-US"));
    let changed = json!({ "autoUpdate": false, "agent": { "maxConcurrentSessions": "many" } });
    track_settings_snapshot(&analytics, Ok(&changed), false);
    track_settings_snapshot(&analytics, Ok(&json!({})), false);
    track_settings_snapshot(&analytics, Err(&"unreadable".into()), false);
    let sent = transport.events();
    let changed =
        json!({ "agent.maxConcurrentSessions": "other", "autoUpdate": "false", "deviations": "2" });
    let snapshots: Vec<&Value> = sent
        .iter()
        .filter(|event| event[0] == "settings_snapshot")
        .collect();
    assert_eq!(
        snapshots,
        [
            &json!(["settings_snapshot", changed]),
            &json!(["settings_snapshot", { "deviations": "0" }]),
        ]
    );
}

/// An id that is known before the counting is on starts nothing, now or later.
#[test]
fn an_id_before_init_starts_nothing() {
    let (analytics, transport) = analytics(telemetry(None, true));
    analytics.set_client_id("id");
    analytics.init();
    analytics.app_ready(app_facts("en-US"));
    analytics.track_event("event", None);
    assert!(transport.events().is_empty());
}

const CACHE: &str = "/data/config/analytics-client-id.json";

async fn client_id(
    files: &MemoryFiles,
    machine_id: impl Future<Output = Result<String, BoxError>> + Send,
) -> String {
    let random = || Uuid::from_u128(0x1234);
    resolve_client_id("/home/alice", Path::new(CACHE), files, machine_id, random).await
}

#[tokio::test]
async fn client_id_comes_from_the_machine_and_then_the_cache() {
    let files = MemoryFiles::default();
    let derived = derive_client_id("hashed", "/home/alice")[..32].to_owned();
    assert_eq!(
        client_id(&files, async { Ok("hashed".to_owned()) }).await,
        derived
    );
    assert_eq!(
        files.all()[CACHE],
        format!("{{\"clientId\":\"{derived}\"}}")
    );
    let unread = async { panic!("the cache answers first") };
    assert_eq!(client_id(&files, unread).await, derived);
}

#[tokio::test]
async fn client_id_keeps_the_first_32_characters_of_an_older_cache() {
    let full = derive_client_id("hashed", "/home/alice");
    for (cached, expected) in [
        (full.as_str(), &full[..32]),
        (
            "123e4567-e89b-12d3-a456-426614174000",
            "123e4567-e89b-12d3-a456-42661417",
        ),
    ] {
        let files = MemoryFiles::default();
        files.create_folder(Path::new("/data/config")).unwrap();
        let text = json!({ "clientId": cached }).to_string();
        files.write(Path::new(CACHE), &text).unwrap();
        assert_eq!(
            client_id(&files, async { Err("unread".into()) }).await,
            expected
        );
    }
}

#[tokio::test]
async fn client_id_is_random_when_the_machine_has_none() {
    for cached in [
        None,
        Some("null"),
        Some("{"),
        Some(r#"{"clientId":""}"#),
        Some(r#"{"clientId":5}"#),
    ] {
        let files = MemoryFiles::default();
        if let Some(cached) = cached {
            files.create_folder(Path::new("/data/config")).unwrap();
            files.write(Path::new(CACHE), cached).unwrap();
        }
        let id = client_id(&files, async { Err("no source".into()) }).await;
        assert_eq!(id, "00000000000000000000000000001234");
        assert!(files.all()[CACHE].contains(&id));
    }
}

#[tokio::test(start_paused = true)]
async fn client_id_is_random_after_three_seconds() {
    let files = MemoryFiles::default();
    let started = tokio::time::Instant::now();
    let id = client_id(&files, std::future::pending()).await;
    assert_eq!(id, "00000000000000000000000000001234");
    assert_eq!(started.elapsed(), Duration::from_millis(3000));
}

struct FakeMachineFacts {
    printed: Result<&'static str, &'static str>,
    system_root: Option<&'static str>,
    calls: Mutex<Vec<(String, Vec<String>, Duration)>>,
}

impl MachineFacts for FakeMachineFacts {
    fn run<'a>(
        &'a self,
        program: &'a str,
        arguments: &'a [&'a str],
        timeout: Duration,
    ) -> ProgramOutput<'a> {
        let arguments = arguments
            .iter()
            .map(|&argument| argument.to_owned())
            .collect();
        self.calls
            .lock()
            .unwrap()
            .push((program.to_owned(), arguments, timeout));
        let printed = self.printed.map(str::to_owned).map_err(BoxError::from);
        Box::pin(std::future::ready(printed))
    }

    fn system_root(&self) -> Option<String> {
        self.system_root.map(str::to_owned)
    }

    fn host_name(&self) -> String {
        "build-host".to_owned()
    }
}

fn machine(
    printed: Result<&'static str, &'static str>,
    system_root: Option<&'static str>,
) -> FakeMachineFacts {
    FakeMachineFacts {
        printed,
        system_root,
        calls: Mutex::default(),
    }
}

fn sha256(text: &str) -> String {
    use sha2::Digest;
    let digest = sha2::Sha256::digest(text);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[tokio::test]
async fn machine_id_asks_each_system_its_own_way() {
    let timeout = Duration::from_millis(3000);
    let files = MemoryFiles::default();
    let key = r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Cryptography";
    for (root, program) in [
        (Some(r"C:\Windows"), r"C:\Windows\System32\reg.exe"),
        (Some("C:/Windows/"), r"C:\Windows\System32\reg.exe"),
        (Some(""), "reg.exe"),
        (None, "reg.exe"),
    ] {
        let facts = machine(Ok("  MachineGuid    REG_SZ    1A2B\r\n"), root);
        let id = read_hashed_machine_id(Platform::Windows, &facts, &files, timeout).await;
        assert_eq!(id.unwrap(), sha256("1a2b"));
        let arguments = ["QUERY", key, "/v", "MachineGuid"]
            .map(str::to_owned)
            .to_vec();
        assert_eq!(
            *facts.calls.lock().unwrap(),
            [(program.to_owned(), arguments, timeout)]
        );
    }

    let facts = machine(Ok("\"IOPlatformUUID\" = \"ABC\"\n"), None);
    let id = read_hashed_machine_id(Platform::MacOs, &facts, &files, timeout).await;
    assert_eq!(id.unwrap(), sha256("abc"));
    let arguments = ["-rd1", "-c", "IOPlatformExpertDevice"]
        .map(str::to_owned)
        .to_vec();
    assert_eq!(
        *facts.calls.lock().unwrap(),
        [("ioreg".to_owned(), arguments, timeout)]
    );

    let facts = machine(Err("no process on Linux"), None);
    let id = read_hashed_machine_id(Platform::Linux, &facts, &files, timeout).await;
    assert_eq!(id.unwrap(), sha256("build-host"));
    let written =
        MemoryFiles::with(&[("/etc/machine-id".to_owned(), "0123AB\n".to_owned())].into());
    let id = read_hashed_machine_id(Platform::Linux, &facts, &*written, timeout).await;
    assert_eq!(id.unwrap(), sha256("0123ab"));
    let dbus = ("/var/lib/dbus/machine-id".to_owned(), "45CD\n".to_owned());
    let both = [("/etc/machine-id".to_owned(), "0123AB\n".to_owned()), dbus];
    let both = MemoryFiles::with(&both.into());
    let id = read_hashed_machine_id(Platform::Linux, &facts, &*both, timeout).await;
    assert_eq!(id.unwrap(), sha256("45cd"));
    assert!(facts.calls.lock().unwrap().is_empty());

    let facts = machine(Err("spawn reg.exe ENOENT"), None);
    let id = read_hashed_machine_id(Platform::Windows, &facts, &files, timeout).await;
    assert_eq!(id.unwrap_err().to_string(), "spawn reg.exe ENOENT");
}

struct FakeSystem;

impl SystemVersion for FakeSystem {
    fn kernel_release(&self) -> String {
        "10.0.26200".to_owned()
    }

    fn mac_version(&self) -> String {
        "15.1.0".to_owned()
    }
}

#[test]
fn system_props_read_os_release_on_linux_only() {
    let release = "NAME=\"Ubuntu\"\nVERSION_ID=\"24.04\"\n".to_owned();
    let files = MemoryFiles::with(&[("/etc/os-release".to_owned(), release)].into());
    let read = |platform, files: &MemoryFiles| {
        let props = read_operating_system_props(platform, &FakeSystem, files);
        (props.os_name, props.os_version)
    };
    let pair = |name: &str, version: &str| (name.to_owned(), version.to_owned());
    assert_eq!(read(Platform::Linux, &files), pair("Ubuntu", "24.04"));
    assert_eq!(
        read(Platform::Linux, &MemoryFiles::default()),
        pair("Linux", "")
    );
    assert_eq!(
        read(Platform::Windows, &files),
        pair("Windows", "10.0.26200")
    );
    assert_eq!(read(Platform::MacOs, &files), pair("macOS", "15.1"));
}

/// Keeps every text it is asked to write, in order.
#[derive(Default)]
struct WrittenTexts(Mutex<Vec<String>>);

impl Files for WrittenTexts {
    fn read(&self, _path: &Path) -> io::Result<Vec<u8>> {
        Err(io::ErrorKind::NotFound.into())
    }

    fn write(&self, path: &Path, text: &str) -> io::Result<()> {
        if path.starts_with("/missing") {
            return Err(io::ErrorKind::NotFound.into());
        }
        self.0.lock().unwrap().push(text.to_owned());
        Ok(())
    }

    fn create_folder(&self, _path: &Path) -> io::Result<()> {
        Ok(())
    }

    fn rename(&self, _from: &Path, _to: &Path) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn background_writes_keep_their_order() {
    let files = Arc::new(WrittenTexts::default());
    let writer = BackgroundFlagWriter::start(Arc::clone(&files) as Arc<dyn Files>).unwrap();
    writer.write("/missing/flags.json".into(), "dropped".to_owned());
    for index in 0..=50 {
        writer.write("/data/flags.json".into(), index.to_string());
    }
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while files.0.lock().unwrap().len() < 51 {
        assert!(
            std::time::Instant::now() < deadline,
            "the last write never landed"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    let in_order: Vec<String> = (0..=50).map(|index| index.to_string()).collect();
    assert_eq!(*files.0.lock().unwrap(), in_order);
}

/// The parts of the app count through this, and ask for the id of the install.
#[test]
fn an_event_counted_by_a_part_is_sent_with_the_others() {
    let (analytics, transport) = analytics(telemetry(Some("1"), false));
    analytics.init();
    let events: Arc<dyn UsageEvents> = Arc::clone(&analytics) as Arc<dyn UsageEvents>;
    assert_eq!(events.client_id(), None);
    analytics.set_client_id("client");
    analytics.app_ready(app_facts("en-US"));
    assert_eq!(events.client_id().as_deref(), Some("client"));
    events.track_event("from_a_part", None);
    let sent = transport.events();
    assert!(sent.contains(&json!(["from_a_part"])), "{sent:?}");
}

#[test]
fn a_file_is_moved_on_this_computer() {
    let folder = tempfile::tempdir().unwrap();
    let (from, to) = (folder.path().join("from"), folder.path().join("to"));
    std::fs::write(&from, "flags").unwrap();
    kangentic_analytics::outside::Files::rename(
        &kangentic_analytics::outside::SystemFiles,
        &from,
        &to,
    )
    .unwrap();
    assert!(!from.exists());
    assert_eq!(std::fs::read_to_string(&to).unwrap(), "flags");
}

/// The words of Node's `process.platform`, which the reports are grouped by.
#[test]
fn each_platform_has_the_name_node_gives_it() {
    for (platform, name) in [
        (Platform::Windows, "win32"),
        (Platform::MacOs, "darwin"),
        (Platform::Linux, "linux"),
    ] {
        assert_eq!(platform.node_name(), name);
    }
}

/// A build of the port can ask for a message to be sent, and nothing leaves.
#[test]
fn the_transport_that_is_off_takes_a_message_and_drops_it() {
    use kangentic_analytics::analytics::umami::UsageTransportOff;

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let request = UmamiRequest {
        method: "POST",
        url: format!("http://{}/api/send", listener.local_addr().unwrap()),
        headers: Vec::new(),
        body: "{}".to_owned(),
    };
    UsageTransportOff.post(request);
    // Long enough for a program to reach itself.
    std::thread::sleep(Duration::from_millis(200));
    let nobody = listener.accept().unwrap_err();
    assert_eq!(nobody.kind(), io::ErrorKind::WouldBlock);
}
