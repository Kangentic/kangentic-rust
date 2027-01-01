//! `agent-launch-report.ts`: what becomes of a start that failed, once per kind of failure in a run.
//!
//! A report says fixed words, buckets and counts. No path, prompt or output of a terminal is in one.

pub mod facts;
mod preflight;
mod session_id;
pub(crate) mod tags;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_identity::CliIdentities;
use kangentic_agent_common::agent::cli::which::ProgramLookup;
use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails, ReportLevel};
use kangentic_analytics::analytics::run_state::Tags;
use kangentic_analytics::analytics::umami::{PropValue, UmamiProps};
use kangentic_analytics::analytics::usage::UsageEvents;
use kangentic_error_reporting::handled_error_copy::{CaughtError, path_free_copy};
use kangentic_error_reporting::user_configuration_error::{AgentUserSetupError, UserSetupFailure};
use kangentic_pty_host::processes::agent_presence::AgentProcessPresence;
use kangentic_pty_host::scheduling_gap::GapSource;
use kangentic_pty_lifecycle::launch_reports::{LaunchPlace, LaunchReports};
use kangentic_pty_lifecycle::lifecycle::agent_output_tracker::{
    AGENT_READY_CEILING_MS, AGENT_START_CEILING_MS,
};
use kangentic_pty_lifecycle::main_thread::MainThread;
use kangentic_pty_lifecycle::session_row::SessionRow;
use kangentic_remote_link::error::RemoteError;
use kangentic_shared_types::{AgentStartupScreen, LaunchStartPath, StoredCliTarget};

pub use preflight::{
    PreflightError, PreflightFailure, caught_remote, describe_timeout, is_expected_before_start,
    is_remote_link_refusal,
};
pub use session_id::{CaptureChecks, Check, OutputReadMoment};

use self::facts::{
    PutTag, agent_tag, is_identified_failure_class, is_user_setup_failure_class, label_of,
    place_of, place_tag_of, shell_label_of, start_wait_tag, typed_line_tag, yes_no,
};
use self::session_id::{CaptureReports, observed};
use super::network::{NetworkCheck, NetworkState};
use super::output_class::LaunchOutputClass;
use crate::registry::ManagedSession;
use crate::turns::{Answer, begin, soon, start_now};
use crate::words::words;

words! {
    /// Where a start failed.
    pub enum LaunchStage {
        Preflight = "preflight",
        PtySpawn = "pty_spawn",
        ShellExit = "shell_exit",
        NeverStarted = "never_started",
        AgentExited = "agent_exited",
        Abandoned = "abandoned",
        StartStalled = "start_stalled",
        RetryOutcome = "retry_outcome",
        PtyPort = "pty_port",
    }
}

impl LaunchStage {
    /// What a report of it is called, so each kind is an issue of its own.
    const fn error_name(self) -> &'static str {
        match self {
            Self::Preflight => "AgentLaunchPreflightError",
            Self::PtySpawn => "Error",
            Self::ShellExit => "AgentLaunchShellExitError",
            Self::NeverStarted => "AgentLaunchNeverStartedError",
            Self::AgentExited => "AgentLaunchAgentExitedError",
            Self::Abandoned => "AgentLaunchAbandonedError",
            Self::StartStalled => "AgentLaunchStartStalledError",
            Self::RetryOutcome => "AgentLaunchRetryOutcomeError",
            Self::PtyPort => "PtyPortDeliveryError",
        }
    }

    /// Whether what is behind the agent's shim can explain it.
    const fn reads_shim(self) -> bool {
        matches!(
            self,
            Self::AgentExited | Self::NeverStarted | Self::Abandoned | Self::StartStalled
        )
    }
}

words! {
    /// What came of the second try after a start that failed.
    pub enum LaunchRetryOutcome {
        Made = "made",
        StartFailed = "start_failed",
        Refused = "refused",
        Overtaken = "overtaken",
        PauseDeclined = "pause_declined",
        PauseFailed = "pause_failed",
        ResumeMiss = "resume_miss",
        NotAllowed = "not_allowed",
        OtherStart = "other_start",
        Stopped = "stopped",
    }
}

words! {
    /// Who ended a session before its agent ran.
    pub enum LaunchEndedBy {
        Pause = "pause",
        Kill = "kill",
        Quit = "quit",
    }
}

words! {
    /// A step of a start that went well, for the log.
    pub enum LaunchStep {
        Spawned = "spawned",
        FirstOutput = "first_output",
        TypedLineRan = "typed_line_ran",
        AgentRan = "agent_ran",
        Exited = "exited",
    }
}

/// `LAUNCH_ABANDON_MS`: a start that is ended later than this with no agent was given up.
pub const LAUNCH_ABANDON_MS: u64 = AGENT_READY_CEILING_MS;

/// The host could not give the output, and why.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct OutputUnreadable(pub String);

/// Asks for everything a terminal printed. The request is made within the call.
pub type OutputReader = Rc<dyn Fn() -> LocalBoxFuture<'static, Result<String, OutputUnreadable>>>;

/// What the reports ask of the rest of the app.
pub struct LaunchParts {
    pub main: MainThread,
    pub errors: Arc<dyn ErrorReports>,
    pub usage: Arc<dyn UsageEvents>,
    pub identities: Arc<CliIdentities>,
    pub find_program: ProgramLookup,
    pub network: Rc<NetworkCheck>,
    /// The terminal host's.
    pub host_gap: Arc<dyn GapSource>,
    pub platform: Platform,
}

/// A failure to report.
struct LaunchFailure {
    stage: LaunchStage,
    cause: String,
    tags: Tags,
    session_label: Option<String>,
    error: Option<Caught>,
    /// The error's message is this app's own, so it is sent as it is.
    message_is_fixed: bool,
    /// What becomes known a little later. The report waits for it.
    outcome_tags: Option<LocalBoxFuture<'static, Tags>>,
    level: ReportLevel,
    /// Nobody was waiting for this agent, as in a start after a restart of the app.
    is_unwatched: bool,
}

impl LaunchFailure {
    fn new(stage: LaunchStage, cause: impl Into<String>, tags: Tags) -> Self {
        Self {
            stage,
            cause: cause.into(),
            tags,
            session_label: None,
            error: None,
            message_is_fixed: false,
            outcome_tags: None,
            level: ReportLevel::Error,
            is_unwatched: false,
        }
    }

    fn is_users_own(&self) -> bool {
        self.error
            .as_ref()
            .is_some_and(|error| error.facts().is_user_configuration)
    }

    fn message(&self) -> String {
        format!(
            "Agent launch failed: {} ({})",
            self.stage.as_str(),
            self.cause
        )
    }

    /// The error to send: a name and message of fixed words, with the frames of the error that was caught.
    fn error_to_send(&self) -> Caught {
        let name = self.stage.error_name();
        let message = self.message();
        let Some(error) = &self.error else {
            return Caught::named(name, &message);
        };
        if self.is_users_own() || self.message_is_fixed {
            return error.clone();
        }
        let original = path_free_copy("agent_launch", error.error(), "").stack;
        let stack = original
            .find('\n')
            .map(|frames| format!("{name}: {message}{}", &original[frames..]));
        let error = CaughtError {
            name: Some(name.to_owned()),
            message,
            stack,
            ..CaughtError::default()
        };
        Caught::new(
            Facts {
                error,
                ..Facts::default()
            },
            None,
        )
    }
}

/// `SessionLaunchFailure`: a session whose start failed.
pub struct SessionLaunchFailure {
    pub session: Rc<ManagedSession>,
    pub stage: LaunchStage,
    pub read_output: Option<OutputReader>,
    pub extra_tags: Tags,
    /// Report it only when the output says what went wrong.
    pub only_when_identified: bool,
    pub agent_process: Option<Answer<AgentProcessPresence>>,
    pub is_unwatched: bool,
}

/// How a class of failure is sent.
#[derive(Default)]
struct SendOptions {
    session_label: Option<String>,
    outcome_tags: Option<LocalBoxFuture<'static, Tags>>,
    is_unwatched: bool,
}

/// `causeOf(outputClass)`
fn cause_of(output_class: LaunchOutputClass) -> &'static str {
    match output_class {
        LaunchOutputClass::NotRead | LaunchOutputClass::Unreadable => "unknown",
        named => named.as_str(),
    }
}

fn user_setup_failure_of(output_class: LaunchOutputClass) -> Option<UserSetupFailure> {
    match output_class {
        LaunchOutputClass::LoginRequired => Some(UserSetupFailure::LoginRequired),
        LaunchOutputClass::BadConfiguration => Some(UserSetupFailure::BadConfiguration),
        _ => None,
    }
}

fn startup_screen_of(tags: &Tags) -> Option<AgentStartupScreen> {
    tags.get("startup_screen")?.parse().ok()
}

/// The reports, and what was reported in this run. The app has one.
pub struct LaunchReporter {
    parts: LaunchParts,
    reported: RefCell<HashSet<String>>,
    stalls_on_user_screen: RefCell<HashSet<String>>,
    /// The longest each shell took to run a typed line.
    slowest_typed_line_ms: RefCell<HashMap<(&'static str, String, String), f64>>,
    capture: CaptureReports,
}

impl LaunchReporter {
    #[must_use]
    pub fn new(parts: LaunchParts) -> Rc<Self> {
        Rc::new(Self {
            parts,
            reported: RefCell::default(),
            stalls_on_user_screen: RefCell::default(),
            slowest_typed_line_ms: RefCell::default(),
            capture: CaptureReports::default(),
        })
    }

    fn now_ms(&self) -> f64 {
        self.parts.main.timers.now_ms()
    }

    fn is_shutting_down(&self) -> bool {
        self.parts.errors.is_shutting_down()
    }

    /// `trackEvent(name, props)`
    fn count(&self, name: &str, props: &[(&str, &str)]) {
        let props: UmamiProps = props
            .iter()
            .map(|(name, value)| ((*name).to_owned(), PropValue::from(*value)))
            .collect();
        self.parts.usage.track_event(name, Some(props));
    }

    fn count_failed_spawn(&self, agent: &str, reason: &str) {
        self.count("spawn_failed", &[("agent", agent), ("reason", reason)]);
    }

    /// `logLaunchStep(session, step)`
    pub fn log_step(self: &Rc<Self>, session: &Rc<ManagedSession>, step: LaunchStep) {
        tracing::info!(
            "[AGENT-LAUNCH] session={} step={} agent={} shell={}",
            label_of(&session.id),
            step.as_str(),
            agent_tag(session.agent_name.as_deref()),
            shell_label_of(&session.shell),
        );
        if step == LaunchStep::Spawned {
            let state = self.parts.network.state_now();
            let session = session.clone();
            self.parts.main.spawn(async move {
                session.network_at_spawn.set(Some(state.await));
            });
        }
    }

    fn network_at_judge(&self) -> LocalBoxFuture<'static, Tags> {
        let state = self.parts.network.state_now();
        async move {
            let mut tags = Tags::new();
            tags.put("network_at_judge", state.await.as_str());
            tags
        }
        .boxed_local()
    }

    /// The network at the start, and also now when no report waits for a fresh look at it.
    fn put_network(&self, tags: &mut Tags, session: &ManagedSession, with_known: bool) {
        let at_spawn = session
            .network_at_spawn
            .get()
            .unwrap_or(NetworkState::Unknown);
        tags.put("network", at_spawn.as_str());
        if with_known {
            let now = self
                .parts
                .network
                .state_if_known()
                .unwrap_or(NetworkState::Unknown);
            tags.put("network_at_judge", now.as_str());
        }
    }

    /// `claimLaunchReport(failure)`: the tags to report with, or `None` when this kind was reported already.
    fn claim(&self, failure: &LaunchFailure) -> Option<Tags> {
        let LaunchFailure {
            stage, cause, tags, ..
        } = failure;
        let stage = stage.as_str();
        let label = failure
            .session_label
            .as_ref()
            .map(|label| format!("session={label} "))
            .unwrap_or_default();
        let facts: Vec<_> = tags
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect();
        tracing::warn!(
            "[AGENT-LAUNCH] {label}stage={stage} cause={cause} {}",
            facts.join(" ")
        );

        let word = |name: &str, missing| tags.get(name).map_or(missing, String::as_str);
        let key = format!(
            "{stage}:{cause}:{}:{}:{}{}",
            word("attempt", "1"),
            word("agent", "none"),
            if failure.is_users_own() {
                "excluded"
            } else {
                "reported"
            },
            if failure.is_unwatched {
                ":unwatched"
            } else {
                ""
            },
        );
        if !self.reported.borrow_mut().insert(key) {
            return None;
        }
        let source = if failure.stage == LaunchStage::PtySpawn {
            "pty_spawn"
        } else {
            "agent_launch"
        };
        let mut event = Tags::new();
        event.put("source", source);
        event.put("stage", stage);
        event.put("cause", cause.as_str());
        event.put("platform", self.parts.platform.as_str());
        event.extend(tags.clone());
        Some(event)
    }

    /// `reportLaunchFailure(failure)`
    fn report(&self, mut failure: LaunchFailure) {
        if let Some(error) = &failure.error {
            error.mark_reported();
        }
        let Some(tags) = self.claim(&failure) else {
            return;
        };
        let error = failure.error_to_send();
        let mut fingerprint = vec![
            "agent-launch".to_owned(),
            failure.stage.as_str().to_owned(),
            failure.cause.clone(),
        ];
        let mut level = failure.level;
        if failure.is_unwatched {
            fingerprint.push("unwatched".to_owned());
            level = ReportLevel::Warning;
        }
        let errors = self.parts.errors.clone();
        let send = move |outcome_tags: Tags| {
            let mut tags = tags;
            tags.extend(outcome_tags);
            let details = ReportDetails {
                tags,
                fingerprint: Some(fingerprint),
                level,
                ..ReportDetails::default()
            };
            errors.report_handled_error(&error, details);
        };
        self.send_at_outcome(failure.outcome_tags.take(), Box::new(send));
    }

    fn send_classified(
        &self,
        session: &ManagedSession,
        stage: LaunchStage,
        cause: &str,
        mut tags: Tags,
        output_class: LaunchOutputClass,
        options: SendOptions,
    ) {
        if stage.reads_shim() && may_name_shims_program(output_class, &tags) {
            tags.extend(self.batch_shim_tags_of(session));
        }
        let options = SendOptions {
            session_label: Some(label_of(&session.id).to_owned()),
            ..options
        };
        self.send_class_of_failure(stage, cause, tags, output_class, options);
    }

    fn send_class_of_failure(
        &self,
        stage: LaunchStage,
        cause: &str,
        mut tags: Tags,
        output_class: LaunchOutputClass,
        options: SendOptions,
    ) {
        let user_setup = user_setup_failure_of(output_class);
        if let Some(failure) = user_setup {
            let mut props = vec![("reason", failure.as_str())];
            if let Some(agent) = tags.get("agent") {
                props.insert(0, ("agent", agent));
            }
            self.count("spawn_failed", &props);
        }
        tags.put("output_class", output_class.as_str());
        self.report(LaunchFailure {
            error: user_setup.map(user_setup_error),
            session_label: options.session_label,
            outcome_tags: options.outcome_tags,
            is_unwatched: options.is_unwatched,
            ..LaunchFailure::new(stage, cause, tags)
        });
    }

    /// `reportRecordedAbandonedLaunch(tags)`: a start that the last run of the app ended with itself.
    pub fn report_recorded_abandoned_launch(&self, tags: Tags) {
        let recorded = tags.get("output_class").map(String::as_str);
        let output_class = recorded
            .and_then(LaunchOutputClass::from_text)
            .unwrap_or(LaunchOutputClass::NotRead);
        let cause = cause_of(output_class);
        self.send_class_of_failure(
            LaunchStage::Abandoned,
            cause,
            tags,
            output_class,
            SendOptions::default(),
        );
    }

    /// `reportSessionLaunchFailure(failure)`
    pub fn report_session_launch_failure(self: &Rc<Self>, failure: SessionLaunchFailure) {
        let SessionLaunchFailure {
            session,
            stage,
            read_output,
            extra_tags,
            only_when_identified,
            agent_process,
            is_unwatched,
        } = failure;
        if session.launch_failure_noted.replace(true) {
            return;
        }
        let mut tags = self.launch_tags_of(&session);
        if stage == LaunchStage::NeverStarted {
            tags.put("typed_line_s", typed_line_tag(&session));
            tags.put("start_wait_s", start_wait_tag(&session, self.now_ms()));
        }
        tags.extend(extra_tags);

        let this = self.clone();
        let of_session = session.clone();
        self.judge_output(&session, read_output, async move |judged: JudgedOutput| {
            let output_class = judged.output_class;
            tags.extend(judged.read_tags);
            if let Some(presence) = agent_process {
                tags.put("agent_process", presence.await.as_str());
            }
            if this.is_shutting_down()
                || only_when_identified && !is_identified_failure_class(output_class)
            {
                return output_class;
            }
            this.put_network(&mut tags, &of_session, judged.network_at_judge.is_none());
            let options = SendOptions {
                outcome_tags: judged.network_at_judge,
                is_unwatched,
                ..SendOptions::default()
            };
            this.send_classified(
                &of_session,
                stage,
                cause_of(output_class),
                tags,
                output_class,
                options,
            );
            output_class
        });
    }

    /// Reads what the terminal printed and has it judged. The row keeps the answer.
    fn judge_output(
        self: &Rc<Self>,
        session: &Rc<ManagedSession>,
        read_output: Option<OutputReader>,
        judge: impl AsyncFnOnce(JudgedOutput) -> LaunchOutputClass + 'static,
    ) {
        let main = &self.parts.main;
        let answer = if let Some(read_output) = read_output {
            let network_at_judge = Some(self.network_at_judge());
            let reading = read_output();
            let (this, session) = (self.clone(), session.clone());
            soon(main, async move {
                let (output_class, read_tags) = match reading.await {
                    Ok(raw) => this.classified_output_of(&session, &raw),
                    Err(OutputUnreadable(_)) => (LaunchOutputClass::Unreadable, Tags::new()),
                };
                judge(JudgedOutput {
                    output_class,
                    read_tags,
                    network_at_judge,
                })
                .await
            })
        } else {
            let not_read = JudgedOutput {
                output_class: LaunchOutputClass::NotRead,
                read_tags: Tags::new(),
                network_at_judge: None,
            };
            begin(main, async move { judge(not_read).await })
        };
        session.launch_output_read.replace(Some(answer));
    }

    /// A start that waits for the user on a screen of the agent's own is no defect, so it is only counted.
    fn count_stall_on_user_screen(
        &self,
        agent: &str,
        session_id: &str,
        screen: AgentStartupScreen,
    ) {
        tracing::warn!(
            "[AGENT-LAUNCH] {agent} stopped at its {screen} screen as session {} started, so nothing is reported.",
            label_of(session_id),
        );
        if !self
            .stalls_on_user_screen
            .borrow_mut()
            .insert(format!("{agent}:{screen}"))
        {
            return;
        }
        self.count(
            "app_error",
            &[
                ("source", "agent_launch"),
                (
                    "message",
                    "An agent start stopped at a startup screen its user answers",
                ),
                ("reason", "start_stalled_on_user_screen"),
                ("agent", agent),
                ("startup_screen", screen.as_str()),
                ("platform", self.parts.platform.as_str()),
            ],
        );
    }

    /// `reportStalledStart(session, readOutput, unwatched)`: an agent that never came to its input box. Whether it told
    /// of its start parts one that the app did not recognize there from one that never got so far.
    pub fn report_stalled_start(
        self: &Rc<Self>,
        session: &Rc<ManagedSession>,
        read_output: Option<OutputReader>,
        is_unwatched: bool,
    ) {
        if session.launch_failure_noted.replace(true) {
            return;
        }
        let mut tags = self.launch_tags_of(session);
        tags.put("resumed", yes_no(session.resuming));
        tags.put("agent_started", observed(&session.agent_start_observed_at));
        if let Some(renderer_from) = session.renderer_from {
            tags.put("renderer_from", renderer_from.as_str());
        }

        let this = self.clone();
        let of_session = session.clone();
        self.judge_output(session, read_output, async move |judged: JudgedOutput| {
            let output_class = judged.output_class;
            if this.is_shutting_down() {
                return output_class;
            }
            if output_class == LaunchOutputClass::StartupScreen
                && let Some(screen) = startup_screen_of(&judged.read_tags)
            {
                let agent = tags.get("agent").map_or("", String::as_str);
                this.count_stall_on_user_screen(agent, &of_session.id, screen);
                return output_class;
            }
            tags.extend(judged.read_tags);
            this.put_network(&mut tags, &of_session, judged.network_at_judge.is_none());
            let options = SendOptions {
                outcome_tags: judged.network_at_judge,
                is_unwatched,
                ..SendOptions::default()
            };
            let cause = cause_of(output_class);
            this.send_classified(
                &of_session,
                LaunchStage::StartStalled,
                cause,
                tags,
                output_class,
                options,
            );
            output_class
        });
    }

    /// `reportLaunchRecovered(session)`: the second try worked.
    pub fn report_launch_recovered(&self, session: &ManagedSession) {
        if session.retry_recovery_noted.replace(true) {
            return;
        }
        let mut tags = self.launch_tags_of(session);
        self.put_network(&mut tags, session, true);
        tags.put("typed_line_s", typed_line_tag(session));
        tags.put("retry", "recovered");
        self.report(LaunchFailure {
            session_label: Some(label_of(&session.id).to_owned()),
            error: Some(Caught::named(
                "AgentLaunchRecoveredError",
                "Agent launch recovered on retry",
            )),
            message_is_fixed: true,
            level: ReportLevel::Warning,
            ..LaunchFailure::new(LaunchStage::NeverStarted, "recovered", tags)
        });
    }

    /// `launchRetryReporterOf(session)`: says what came of the second try. The row can be gone by then, so what
    /// it says is taken now.
    pub fn launch_retry_reporter_of(
        self: &Rc<Self>,
        session: &Rc<ManagedSession>,
    ) -> impl Fn(LaunchRetryOutcome) + 'static {
        let mut tags = self.launch_tags_of(session);
        self.put_network(&mut tags, session, false);
        tags.put("typed_line_s", typed_line_tag(session));
        let (this, session) = (self.clone(), session.clone());
        move |outcome| {
            let read = session.launch_output_read.borrow().clone();
            let (reporter, session, mut tags) = (this.clone(), session.clone(), tags.clone());
            this.parts.main.spawn(async move {
                let output_class = match read {
                    Some(read) => read.await,
                    None => LaunchOutputClass::NotRead,
                };
                if reporter.is_shutting_down() || is_user_setup_failure_class(output_class) {
                    return;
                }
                tags.put("output_class", output_class.as_str());
                tags.put("retry", outcome.as_str());
                reporter.report(LaunchFailure {
                    session_label: Some(label_of(&session.id).to_owned()),
                    level: ReportLevel::Warning,
                    ..LaunchFailure::new(LaunchStage::RetryOutcome, outcome.as_str(), tags)
                });
            });
        }
    }

    /// `reportPtyPortFailure()`: a window got no line of its own to the terminal host.
    pub fn report_pty_port_failure(&self) {
        self.report(LaunchFailure::new(
            LaunchStage::PtyPort,
            "not_delivered",
            Tags::new(),
        ));
    }

    /// `noteTypedLineRan(session)`
    pub fn note_typed_line_ran(self: &Rc<Self>, session: &Rc<ManagedSession>) {
        let Some(ran_at) = session.agent_output_at.get() else {
            return;
        };
        self.arm_after_line_read(session, ran_at);
        let elapsed_ms = ran_at - session.started_at_ms();
        if !(0.0..AGENT_START_CEILING_MS).contains(&elapsed_ms) {
            return;
        }
        let mut slowest = self.slowest_typed_line_ms.borrow_mut();
        let slowest = slowest
            .entry(typed_line_shell_key(session))
            .or_insert(elapsed_ms);
        *slowest = slowest.max(elapsed_ms);
    }

    /// `stoppedBeforeShellsUsualLine(session)`: it was ended before its shell can have run the line, going by
    /// how long that shell has taken.
    #[must_use]
    pub fn stopped_before_shells_usual_line(&self, session: &ManagedSession) -> bool {
        if session.agent_output_at.get().is_some() {
            return false;
        }
        let slowest = self.slowest_typed_line_ms.borrow();
        slowest
            .get(&typed_line_shell_key(session))
            .is_some_and(|slowest| self.now_ms() - session.started_at_ms() < *slowest)
    }

    /// `countStopBeforeShellsUsualLine(session, endedBy)`
    pub fn count_stop_before_shells_usual_line(
        &self,
        session: &ManagedSession,
        ended_by: LaunchEndedBy,
    ) {
        let agent = agent_tag(session.agent_name.as_deref());
        let shell = shell_label_of(&session.shell);
        let ended_by = ended_by.as_str();
        tracing::info!(
            "[AGENT-LAUNCH] session={} stage=abandoned counted=stopped_before_shells_usual_line \
             ended_by={ended_by} agent={agent} shell={shell}",
            label_of(&session.id),
        );
        self.count(
            "app_error",
            &[
                ("source", "agent_launch"),
                (
                    "message",
                    "A launch was stopped before its shell had run the typed line, sooner than that shell takes",
                ),
                ("reason", "stopped_before_shells_usual_line"),
                ("agent", agent),
                ("shell", shell),
                ("ended_by", ended_by),
                ("platform", self.parts.platform.as_str()),
            ],
        );
    }
}

/// What the output of a failed start said.
struct JudgedOutput {
    output_class: LaunchOutputClass,
    read_tags: Tags,
    /// A look at the network, made when the output was asked for.
    network_at_judge: Option<LocalBoxFuture<'static, Tags>>,
}

/// `mayNameShimsProgram(outputClass, tags)`: whether the output can be about the program behind a shim.
fn may_name_shims_program(output_class: LaunchOutputClass, tags: &Tags) -> bool {
    match output_class {
        LaunchOutputClass::NoSuchFile
        | LaunchOutputClass::ExecFormat
        | LaunchOutputClass::FileInUse
        | LaunchOutputClass::PermissionDenied => true,
        LaunchOutputClass::CommandNotFound => matches!(
            tags.get("unrecognized_term").map(String::as_str),
            Some("shim_program" | "other")
        ),
        _ => false,
    }
}

fn user_setup_error(failure: UserSetupFailure) -> Caught {
    let error = AgentUserSetupError { failure };
    let error = CaughtError {
        name: Some(AgentUserSetupError::NAME.to_owned()),
        message: error.to_string(),
        ..CaughtError::default()
    };
    Caught::new(
        Facts {
            error,
            is_user_configuration: true,
            ..Facts::default()
        },
        None,
    )
}

/// Each shell of each place has its own pace.
fn typed_line_shell_key(session: &ManagedSession) -> (&'static str, String, String) {
    let host_id = session.host_id.clone().unwrap_or_default();
    (
        place_tag_of(session).as_str(),
        host_id,
        session.shell.clone(),
    )
}

impl LaunchReports for LaunchReporter {
    fn preflight_tags(
        &self,
        agent: Option<&str>,
        agent_cli_version: Option<&str>,
        start_path: LaunchStartPath,
        place: LaunchPlace,
    ) -> Tags {
        let mut tags = preflight::preflight_tags_of(agent, agent_cli_version, start_path);
        tags.put("place", place.as_str());
        tags
    }

    fn place_of(&self, cli_target: Option<&StoredCliTarget>, shell: &str) -> LaunchPlace {
        place_of(None, cli_target, shell)
    }

    fn is_remote_link_refusal(&self, error: &RemoteError) -> bool {
        is_remote_link_refusal(&preflight::caught_remote(error))
    }

    fn shell_label(&self, shell: &str) -> String {
        shell_label_of(shell).to_owned()
    }

    fn host_request_wait_tags(&self, error: &RemoteError) -> Tags {
        preflight::host_request_wait_tags(error)
    }

    fn claim_spawn_report(&self, cause: &str, tags: Tags) -> Option<Tags> {
        self.claim(&LaunchFailure::new(LaunchStage::PtySpawn, cause, tags))
    }

    fn send_at_outcome(
        &self,
        settled: Option<LocalBoxFuture<'static, Tags>>,
        send: Box<dyn FnOnce(Tags)>,
    ) {
        let Some(settled) = settled else {
            send(Tags::new());
            return;
        };
        let errors = self.parts.errors.clone();
        // With an outcome that is known already, the report goes ahead of whoever waits for the same start.
        start_now(&self.parts.main, async move {
            let tags = settled.await;
            if !errors.is_shutting_down() {
                send(tags);
            }
        });
    }

    fn note_session_id_capture_window_opened(&self, row: &Rc<dyn SessionRow>) {
        self.capture
            .note_window_opened(row, self.parts.host_gap.mark());
    }
}
