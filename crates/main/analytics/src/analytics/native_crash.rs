//! Corrects the report of a native crash. The SDK sends whatever dump it finds, so the dump may be about
//! another program, or about an earlier run of the app than the one that reports it.

use serde_json::{Value, json};

use super::event::{
    CRASHPAD_KEY_PREFIX, ErrorEvent, context, context_mut, drop_crashpad_notes, edit_members, tag,
};
use super::minidump::{MinidumpError, MinidumpIdentity};
use super::renderer_classification::{ARTIFACT_VIEWER_RENDERER_NAME, BROWSER_GUEST_RENDERER_NAME};
use super::reportable_module::{module_basename, reportable_module_name};
use super::run_uptime::{PreviousRun, QuitBy, RunExit};
use crate::js;

pub const FOREIGN_CRASH_MESSAGE: &str = "Foreign process crash reached Kangentic's crash database";
pub const FOREIGN_CRASH_FINGERPRINT: [&str; 1] = ["foreign-process-crash"];
pub const QUIT_BEGUN_CRASH_FINGERPRINT: [&str; 2] = ["{{ default }}", "quit-begun"];
pub const BROWSER_GUEST_CRASH_MESSAGE: &str = "A Browser pane page crashed";
pub const BROWSER_GUEST_CRASH_FINGERPRINT_PREFIX: &str = "browser-guest-crash";
pub const ARTIFACT_VIEWER_CRASH_MESSAGE: &str = "An artifact viewer page crashed";
pub const ARTIFACT_VIEWER_CRASH_FINGERPRINT_PREFIX: &str = "artifact-viewer-crash";

const FRAMEWORK_IN_BUNDLE: &str = "/Contents/Frameworks/Electron Framework.framework/";
/// A dump holds the second it was written in, and no part of it.
const CRASH_TIME_RESOLUTION_MS: i64 = 1000;
const RUN_START_SLACK_MS: i64 = 2 * CRASH_TIME_RESOLUTION_MS;
const FAILSAFE_TEARDOWN_SLACK_MS: i64 = CRASH_TIME_RESOLUTION_MS;

/// What the app knows about itself when a crash is reported.
#[derive(Debug, Clone, PartialEq)]
pub struct NativeCrashContext {
    pub install_root: String,
    /// Empty in an unpackaged run, whose program shares its name with every other Electron.
    pub app_executable_name: String,
    pub app_version: String,
    pub case_insensitive_paths: bool,
    pub previous_run: Option<PreviousRun>,
    pub shutting_down: bool,
    /// How long a quit may take before the app is ended: `HARD_SHUTDOWN_DEADLINE_MS`.
    pub hard_shutdown_deadline_ms: i64,
}

/// Whose crash it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeCrashOwner {
    /// Another program's, so its dump is not sent.
    Foreign,
    /// The app's own, or not known.
    Ours,
}

fn is_under_root(path: &str, root: &str) -> bool {
    if root.is_empty() {
        return false;
    }
    path.strip_prefix(root).is_some_and(|rest| {
        root.ends_with(['/', '\\']) || rest.is_empty() || rest.starts_with(['/', '\\'])
    })
}

fn is_our_module(module_path: &str, app: &NativeCrashContext) -> bool {
    let comparable = |text: &str| {
        if app.case_insensitive_paths {
            text.to_lowercase()
        } else {
            text.to_owned()
        }
    };
    let path = comparable(module_path);
    if is_under_root(&path, &comparable(&app.install_root)) {
        return true;
    }
    let executable = &app.app_executable_name;
    !executable.is_empty()
        && (module_basename(&path) == comparable(executable)
            || module_path.contains(&format!("/{executable}.app{FRAMEWORK_IN_BUNDLE}")))
}

/// `Kangentic@0.39.0` with another version. A release with no `@` stays as it is.
fn with_release_version(release: &str, version: &str) -> String {
    release.rfind('@').map_or_else(
        || release.to_owned(),
        |at| format!("{}{version}", &release[..=at]),
    )
}

const fn second_of(milliseconds: i64) -> i64 {
    milliseconds.div_euclid(CRASH_TIME_RESOLUTION_MS) * CRASH_TIME_RESOLUTION_MS
}

/// What is known about the quit of the run that crashed.
#[derive(Default)]
struct QuitState {
    quit_begun: Option<bool>,
    previous_run_exit: Option<RunExit>,
    quit_by: Option<QuitBy>,
}

#[expect(
    clippy::cast_precision_loss,
    reason = "a time in milliseconds is far under 2^53"
)]
fn quit_state(
    found_at_startup: bool,
    crashed_at: Option<i64>,
    app: &NativeCrashContext,
) -> QuitState {
    if !found_at_startup {
        return QuitState {
            quit_begun: Some(app.shutting_down),
            ..QuitState::default()
        };
    }
    let Some((previous, crashed_at)) = app.previous_run.as_ref().zip(crashed_at) else {
        return QuitState::default();
    };
    let last_alive_at = previous
        .last_alive_at
        .as_deref()
        .and_then(js::parse_iso_time);
    let Some(last_alive_at) = last_alive_at else {
        return QuitState::default();
    };
    let run_started_at = last_alive_at as f64 - previous.uptime_seconds.get() * 1000.0;
    if (crashed_at as f64) < run_started_at - RUN_START_SLACK_MS as f64 {
        return QuitState::default();
    }
    let quit_begun = match previous.exit {
        RunExit::Abrupt => Some(false),
        RunExit::Clean => Some(crashed_at >= second_of(last_alive_at)),
        RunExit::Failsafe => {
            let first = second_of(last_alive_at - app.hard_shutdown_deadline_ms);
            let last = second_of(last_alive_at) + FAILSAFE_TEARDOWN_SLACK_MS;
            (first..=last).contains(&crashed_at).then_some(true)
        }
    };
    QuitState {
        quit_begun,
        previous_run_exit: Some(previous.exit),
        quit_by: previous.quit_by.filter(|_| quit_begun == Some(true)),
    }
}

fn started_after_crash(app_start_time: Option<&Value>, crashed_at: Option<i64>) -> bool {
    let started_at = app_start_time
        .and_then(Value::as_str)
        .and_then(js::parse_iso_time);
    started_at
        .zip(crashed_at)
        .is_some_and(|(started_at, crashed_at)| started_at > crashed_at + CRASH_TIME_RESOLUTION_MS)
}

fn to_foreign_crash_warning(
    event: &mut ErrorEvent,
    identity: &MinidumpIdentity,
    app: &NativeCrashContext,
    found_at_startup: bool,
) {
    event.insert("level".to_owned(), json!("warning"));
    event.insert("message".to_owned(), json!(FOREIGN_CRASH_MESSAGE));
    event.insert("fingerprint".to_owned(), json!(FOREIGN_CRASH_FINGERPRINT));
    event.shift_remove("exception");
    event.shift_remove("breadcrumbs");
    edit_members(event, "tags", |tags| {
        let module = reportable_module_name(identity.main_module());
        tags.insert("module".to_owned(), json!(module));
        tags.shift_remove("event.process");
        tags.shift_remove("exit.reason");
    });
    drop_crashpad_notes(event);
    let native_crash = js::object([
        (
            "crash_time",
            identity.crashed_at.map(|at| json!(js::iso_time(at))),
        ),
        ("uploaded_by_version", Some(json!(app.app_version))),
        ("found_at_startup", Some(json!(found_at_startup))),
    ]);
    edit_members(event, "contexts", |contexts| {
        contexts.insert("native_crash".to_owned(), native_crash);
    });
}

/// Whether the page that crashed was a Browser pane's or the artifact viewer's.
#[must_use]
pub fn is_guest_page_crash_event(event: &ErrorEvent) -> bool {
    matches!(
        tag(event, "event.process"),
        Some(BROWSER_GUEST_RENDERER_NAME | ARTIFACT_VIEWER_RENDERER_NAME)
    )
}

/// The SDK leaves `unknown` on a crash of the app's own window. The dump says it was one.
pub fn restore_own_renderer_process_tag(event: &mut ErrorEvent) {
    if tag(event, "event.environment") != Some("native")
        || tag(event, "event.process") != Some("unknown")
    {
        return;
    }
    let process_type = context(event, "electron")
        .and_then(|electron| electron.get(&format!("{CRASHPAD_KEY_PREFIX}process_type")))
        .and_then(Value::as_str);
    let is_renderer =
        process_type.is_some_and(|kind| kind.replacen("-process", "", 1) == "renderer");
    if is_renderer {
        edit_members(event, "tags", |tags| {
            tags.insert("event.process".to_owned(), json!("renderer"));
        });
    }
}

/// A page that is not the app's own crashed, which is a warning and says nothing about the page.
pub fn to_guest_page_crash_warning(event: &mut ErrorEvent) {
    let exit_reason = tag(event, "exit.reason").unwrap_or("unknown").to_owned();
    let (message, prefix) = if tag(event, "event.process") == Some(ARTIFACT_VIEWER_RENDERER_NAME) {
        (
            ARTIFACT_VIEWER_CRASH_MESSAGE,
            ARTIFACT_VIEWER_CRASH_FINGERPRINT_PREFIX,
        )
    } else {
        (
            BROWSER_GUEST_CRASH_MESSAGE,
            BROWSER_GUEST_CRASH_FINGERPRINT_PREFIX,
        )
    };
    event.insert("level".to_owned(), json!("warning"));
    event.insert("message".to_owned(), json!(message));
    event.insert("fingerprint".to_owned(), json!([prefix, exit_reason]));
    event.shift_remove("exception");
    if let Some(electron) = context_mut(event, "electron") {
        electron.shift_remove("crashed_url");
    }
    drop_crashpad_notes(event);
}

/// Puts the version that crashed in the release. Says whether that changed it.
fn correct_release(event: &mut ErrorEvent, crashed_version: Option<&str>) -> bool {
    let release = event.get("release").and_then(Value::as_str);
    let Some((release, version)) = release.zip(crashed_version) else {
        return false;
    };
    let corrected = with_release_version(release, version);
    let changed = corrected != release;
    if changed {
        event.insert("release".to_owned(), json!(corrected));
    }
    changed
}

/// Takes out what describes the run that reports the crash. Says whether there was any.
fn correct_scope(
    event: &mut ErrorEvent,
    crashed_version: Option<&str>,
    crashed_at: Option<i64>,
) -> bool {
    let Some(app) = context_mut(event, "app") else {
        return false;
    };
    let reported_version = app.get("app_version").and_then(Value::as_str);
    let other_version = reported_version
        .zip(crashed_version)
        .is_some_and(|(reported, crashed)| reported != crashed);
    if !other_version && !started_after_crash(app.get("app_start_time"), crashed_at) {
        return false;
    }
    if let Some(version) = crashed_version {
        app.insert("app_version".to_owned(), json!(version));
    }
    for name in ["app_start_time", "app_memory", "free_memory"] {
        app.shift_remove(name);
    }
    edit_members(event, "contexts", |contexts| {
        contexts.shift_remove("host_memory");
        contexts.shift_remove("host_memory_census");
    });
    true
}

/// Rewrites the report by what its dump says. A dump that could not be read changes nothing.
pub fn correct_native_crash_event(
    event: &mut ErrorEvent,
    identity: Result<&MinidumpIdentity, &MinidumpError>,
    app: &NativeCrashContext,
) -> NativeCrashOwner {
    let Ok(identity) = identity else {
        return NativeCrashOwner::Ours;
    };
    // The SDK names an exit reason only for a crash it saw happen.
    let found_at_startup = event
        .get("tags")
        .and_then(|tags| tags.get("exit.reason"))
        .is_none();
    let modules = &identity.module_names;
    if !modules.is_empty() && !modules.iter().any(|module| is_our_module(module, app)) {
        to_foreign_crash_warning(event, identity, app, found_at_startup);
        return NativeCrashOwner::Foreign;
    }
    let crashed_version = identity.crashed_version();
    let mut release_corrected = false;
    let mut scope_corrected = false;
    if found_at_startup {
        event.shift_remove("breadcrumbs");
        release_corrected = correct_release(event, crashed_version);
        scope_corrected = correct_scope(event, crashed_version, identity.crashed_at);
    }
    let quit = quit_state(found_at_startup, identity.crashed_at, app);
    if quit.quit_begun == Some(true) {
        event.insert(
            "fingerprint".to_owned(),
            json!(QUIT_BEGUN_CRASH_FINGERPRINT),
        );
    }
    let main_module = identity.main_module().filter(|module| !module.is_empty());
    let native_crash = js::object([
        (
            "crash_time",
            identity.crashed_at.map(|at| json!(js::iso_time(at))),
        ),
        ("crashed_version", crashed_version.map(Value::from)),
        ("uploaded_by_version", Some(json!(app.app_version))),
        (
            "main_module",
            main_module.map(|module| json!(module_basename(module))),
        ),
        ("module_count", Some(json!(modules.len()))),
        ("found_at_startup", Some(json!(found_at_startup))),
        ("release_corrected", Some(json!(release_corrected))),
        ("scope_corrected", Some(json!(scope_corrected))),
        ("quit_begun", quit.quit_begun.map(Value::from)),
        (
            "previous_run_exit",
            quit.previous_run_exit.map(|exit| json!(exit)),
        ),
        ("quit_by", quit.quit_by.map(|quit_by| json!(quit_by))),
    ]);
    edit_members(event, "contexts", |contexts| {
        contexts.insert("native_crash".to_owned(), native_crash);
    });
    NativeCrashOwner::Ours
}
