//! Starts that fail, and the reports about them. What the rest of the app answers comes from the recording.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_analytics::analytics::run_state::Tags;
use kangentic_analytics::analytics::umami::UmamiProps;
use kangentic_analytics::analytics::usage::UsageEvents;
use kangentic_remote_link::error::RemoteError;
use kangentic_shared_types::{LaunchStartPath, Number, StoredCliTarget};
use serde::Deserialize;
use serde_json::{Value, json};

use super::log::StoryLog;
use crate::Platform;
use crate::launch_reports::{FailureReports, LaunchPlace, LaunchReports};
use crate::session_row::SessionRow;
use crate::spawn::start_error::{
    HostRequestCause, LiveRefusal, LiveRefusalOutcome, OldKill, StartError, TimeoutFacts,
};

/// `Failure` of the recordings.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Failure {
    name: String,
    message: String,
    code: Option<String>,
    errno: Option<Number>,
    cause: Option<Box<Failure>>,
    live_refusal: Option<RecordedRefusal>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecordedRefusal {
    outcome: LiveRefusalOutcome,
    ran_for_ms: i64,
    old_kill: Option<OldKill>,
}

impl Failure {
    pub fn error(&self) -> RemoteError {
        RemoteError {
            code: self.code.clone(),
            errno: self.errno,
            cause: self.cause.as_ref().map(|cause| Box::new(cause.error())),
            ..RemoteError::named(&self.name, &self.message)
        }
    }

    pub fn start_error(&self) -> StartError {
        StartError {
            live_refusal: self.live_refusal.as_ref().map(|refusal| LiveRefusal {
                outcome: refusal.outcome,
                ran_for_ms: refusal.ran_for_ms,
                old_kill: refusal.old_kill,
                live_session_ids: None,
            }),
            ..self.error().into()
        }
    }
}

/// `answersOf` of the recordings.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Answers {
    host_cause: Option<String>,
    refused_by_link: bool,
    wait: Tags,
    request: Tags,
    shell_label: String,
}

struct Noted(Tags);

impl TimeoutFacts for Noted {
    fn request_tags(&self) -> Tags {
        self.0.clone()
    }

    fn settled_tags(&self) -> Option<LocalBoxFuture<'static, Tags>> {
        None
    }
}

impl Answers {
    /// Of a start the terminal host answered, in a shell with this label.
    pub fn in_shell(label: &str) -> Self {
        Self {
            shell_label: label.to_owned(),
            ..Self::default()
        }
    }

    pub fn host_request(&self) -> Option<HostRequestCause> {
        match self.host_cause.as_deref()? {
            "host_timeout" => Some(HostRequestCause::Timeout(Some(Rc::new(Noted(
                self.request.clone(),
            ))))),
            _ => Some(HostRequestCause::Exited),
        }
    }
}

/// The launch reports, which log each claimed report as the original does.
pub struct FakeLaunches {
    pub log: StoryLog,
    pub answers: Answers,
    /// A report that waits for its request's outcome.
    pub held: RefCell<Option<(LocalBoxFuture<'static, Tags>, Send)>>,
}

type Send = Box<dyn FnOnce(Tags)>;

impl FakeLaunches {
    /// Lets the outcome that a report waits for be known.
    pub fn settle(&self) {
        let (settled, send) = self.held.take().unwrap();
        send(settled.now_or_never().unwrap());
    }
}

fn owned(name: &str, value: &str) -> (String, String) {
    (name.to_owned(), value.to_owned())
}

impl LaunchReports for FakeLaunches {
    fn preflight_tags(
        &self,
        agent: Option<&str>,
        agent_cli_version: Option<&str>,
        start_path: LaunchStartPath,
        place: LaunchPlace,
    ) -> Tags {
        let is_retry = start_path == LaunchStartPath::Retry;
        Tags::from([
            owned("agent", agent.unwrap_or("none")),
            owned("agent_cli_version", agent_cli_version.unwrap_or("unknown")),
            owned("start_path", json!(start_path).as_str().unwrap()),
            owned("attempt", if is_retry { "2" } else { "1" }),
            owned("place", place.as_str()),
        ])
    }

    fn place_of(&self, cli_target: Option<&StoredCliTarget>, shell: &str) -> LaunchPlace {
        match cli_target {
            Some(StoredCliTarget::StoredSshCliTarget(_)) => LaunchPlace::Ssh,
            Some(StoredCliTarget::StoredWslCliTarget(_)) => LaunchPlace::Wsl,
            None if shell.starts_with("wsl") => LaunchPlace::Wsl,
            None => LaunchPlace::Local,
        }
    }

    fn is_remote_link_refusal(&self, _error: &RemoteError) -> bool {
        self.answers.refused_by_link
    }

    fn shell_label(&self, _shell: &str) -> String {
        self.answers.shell_label.clone()
    }

    fn host_request_wait_tags(&self, _error: &RemoteError) -> Tags {
        self.answers.wait.clone()
    }

    fn claim_spawn_report(&self, cause: &str, tags: Tags) -> Option<Tags> {
        let written: String = tags
            .iter()
            .map(|(name, value)| format!(" {name}={value}"))
            .collect();
        self.log.push(format!(
            "[AGENT-LAUNCH] stage=pty_spawn cause={cause}{written}"
        ));
        Some(tags)
    }

    fn send_at_outcome(
        &self,
        settled: Option<LocalBoxFuture<'static, Tags>>,
        send: Box<dyn FnOnce(Tags)>,
    ) {
        match settled {
            Some(settled) => *self.held.borrow_mut() = Some((settled, send)),
            None => send(Tags::new()),
        }
    }

    fn note_session_id_capture_window_opened(&self, row: &Rc<dyn SessionRow>) {
        self.log
            .push(json!(["unrecorded", "capture window", row.id()]));
    }
}

/// The counted events, and the errors that were reported.
pub struct FakeOutside {
    log: StoryLog,
    reported: Mutex<Vec<Value>>,
    last_tags: Mutex<Tags>,
}

impl FakeOutside {
    /// `['built', ...]` of the recordings.
    pub fn built(&self) -> Value {
        let mut built = vec![json!("built")];
        built.append(&mut self.reported.lock().unwrap());
        Value::Array(built)
    }

    pub fn last_tags(&self) -> Tags {
        self.last_tags.lock().unwrap().clone()
    }
}

impl UsageEvents for FakeOutside {
    fn track_event(&self, name: &str, props: Option<UmamiProps>) {
        self.log.push(json!(["count", name, props]));
    }

    fn client_id(&self) -> Option<String> {
        None
    }
}

impl ErrorReports for FakeOutside {
    fn report_handled_error(&self, error: &Caught, details: ReportDetails) -> bool {
        assert!(details.tags.contains_key("shell"), "{:?}", details.tags);
        self.reported
            .lock()
            .unwrap()
            .push(json!([error.error().name, error.error().message]));
        *self.last_tags.lock().unwrap() = details.tags;
        true
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

/// The reports of a story, with what they send.
pub fn failure_reports(
    log: &StoryLog,
    answers: Answers,
    platform: Platform,
) -> (FailureReports, Arc<FakeOutside>) {
    let outside = Arc::new(FakeOutside {
        log: log.clone(),
        reported: Mutex::default(),
        last_tags: Mutex::default(),
    });
    let reports = FailureReports {
        launches: Rc::new(FakeLaunches {
            log: log.clone(),
            answers,
            held: RefCell::default(),
        }),
        usage: outside.clone(),
        errors: outside.clone(),
        platform,
        arch: "x64",
    };
    (reports, outside)
}
