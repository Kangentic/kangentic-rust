//! What a row says about how its agent started and ended.

use kangentic_analytics::analytics::run_state::Tags;
use kangentic_pty_lifecycle::launch_reports::LaunchPlace;
use kangentic_pty_output::process_tag::tag::parse_wsl_shell_spec;
use kangentic_shared_domain::js;
use kangentic_shared_domain::utils::shell_program_name;
use kangentic_shared_types::{LaunchStartPath, StoredCliTarget};

use crate::registry::ManagedSession;
use crate::reports::output_class::LaunchOutputClass;

/// Sets one tag. A tag that is there keeps its place and gets the new value, as in a JavaScript object.
pub(crate) trait PutTag {
    fn put(&mut self, name: &str, value: impl Into<String>);
}

impl PutTag for Tags {
    fn put(&mut self, name: &str, value: impl Into<String>) {
        self.insert(name.to_owned(), value.into());
    }
}

/// A text that is there and not empty.
pub(crate) fn filled(text: Option<&String>) -> Option<&str> {
    text.map(String::as_str).filter(|text| !text.is_empty())
}

pub(crate) const fn yes_no(yes: bool) -> &'static str {
    if yes { "yes" } else { "no" }
}

/// The first eight characters of a session's id, which a log line names it by.
pub(crate) fn label_of(session_id: &str) -> &str {
    js::first_units(session_id, 8)
}

/// The shells a report names. Any other could be a path or a name of the user's.
const REPORTED_SHELLS: [&str; 10] = [
    "bash",
    "zsh",
    "fish",
    "nu",
    "pwsh",
    "powershell",
    "sh",
    "dash",
    "ksh",
    "cmd",
];

/// `shellLabelOf(shell)`
#[must_use]
pub fn shell_label_of(shell: &str) -> &'static str {
    let program = shell_program_name(shell);
    REPORTED_SHELLS
        .into_iter()
        .find(|known| *known == program)
        .unwrap_or("other")
}

/// `agentTag(agentName)`: an agent's id, or a word for what is none.
pub(crate) fn agent_tag(agent: Option<&str>) -> &str {
    let is_id = |name: &str| {
        name.len() <= 32
            && !name.starts_with('-')
            && name
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    };
    match agent {
        None | Some("") => "none",
        Some(name) if is_id(name) => name,
        Some(_) => "other",
    }
}

const SECONDS_BUCKETS: [(f64, &str); 6] = [
    (1.0, "<1"),
    (5.0, "1-5"),
    (15.0, "5-15"),
    (30.0, "15-30"),
    (60.0, "30-60"),
    (300.0, "60-300"),
];

pub(crate) fn seconds_bucket(milliseconds: f64) -> &'static str {
    let seconds = milliseconds / 1000.0;
    SECONDS_BUCKETS
        .iter()
        .find(|(below, _)| seconds < *below)
        .map_or(">300", |(_, label)| label)
}

/// `attemptOf(startPath)`
pub(crate) fn attempt_of(start_path: Option<LaunchStartPath>) -> &'static str {
    if start_path == Some(LaunchStartPath::Retry) {
        "2"
    } else {
        "1"
    }
}

pub(crate) fn start_path_of(session: &ManagedSession) -> &'static str {
    session
        .start_path
        .unwrap_or(LaunchStartPath::Board)
        .as_str()
}

pub(super) fn place_of(
    host_id: Option<&str>,
    target: Option<&StoredCliTarget>,
    shell: &str,
) -> LaunchPlace {
    if host_id.is_some() || matches!(target, Some(StoredCliTarget::StoredSshCliTarget(_))) {
        LaunchPlace::Ssh
    } else if target.is_some() || parse_wsl_shell_spec(shell).is_some() {
        LaunchPlace::Wsl
    } else {
        LaunchPlace::Local
    }
}

/// `placeTagOf(session)`
#[must_use]
pub fn place_tag_of(session: &ManagedSession) -> LaunchPlace {
    let host_id = filled(session.host_id.as_ref());
    place_of(host_id, session.cli_target.as_ref(), &session.shell)
}

/// Whether the agent runs on this computer itself, as far as its files and programs go.
pub(super) fn runs_here(session: &ManagedSession) -> bool {
    filled(session.host_id.as_ref()).is_none()
        && session.cli_target.is_none()
        && parse_wsl_shell_spec(&session.shell).is_none()
}

/// `hasAgentRunEvidence(session)`
#[must_use]
pub fn has_agent_run_evidence(session: &ManagedSession) -> bool {
    has_agent_own_run_evidence(session) || session.agent_hook_observed_at.get().is_some()
}

/// `hasAgentOwnRunEvidence(session)`: only what the agent itself can have caused.
#[must_use]
pub fn has_agent_own_run_evidence(session: &ManagedSession) -> bool {
    [
        &session.agent_start_observed_at,
        &session.alt_screen_entered_at,
        &session.agent_end_signaled_at,
        &session.agent_hook_line_at,
        &session.agent_own_event_at,
        &session.agent_id_reported_at,
    ]
    .iter()
    .any(|moment| moment.get().is_some())
}

/// `launchNeverStarted(session)`
#[must_use]
pub fn launch_never_started(session: &ManagedSession) -> bool {
    session.reports_agent_start && !has_agent_run_evidence(session)
}

/// `launchShowedNoAgent(session)`: the same with the stand-ins set aside, which a shell's output makes too.
#[must_use]
pub fn launch_showed_no_agent(session: &ManagedSession) -> bool {
    session.reports_agent_start && !has_agent_own_run_evidence(session)
}

/// `launchOwesAgentSign(session)`: no sign of the agent's own, and no stand-in since its shell ran the typed line.
/// Before that line no agent had the prompt, so a stand-in says nothing.
#[must_use]
pub fn launch_owes_agent_sign(session: &ManagedSession) -> bool {
    launch_showed_no_agent(session)
        && (session.agent_output_at.get().is_none()
            || session.agent_hook_observed_at.get().is_none())
}

/// `typedLineUnseen(session)`: a shell whose clear nobody recognizes never shows the line.
#[must_use]
pub fn typed_line_unseen(session: &ManagedSession) -> bool {
    session.agent_output_at.get().is_none() && !has_agent_own_run_evidence(session)
}

/// `isIdentifiedFailureClass(outputClass)`
#[must_use]
pub const fn is_identified_failure_class(output_class: LaunchOutputClass) -> bool {
    !matches!(
        output_class,
        LaunchOutputClass::Other
            | LaunchOutputClass::NotRead
            | LaunchOutputClass::Unreadable
            | LaunchOutputClass::StartupScreen
    )
}

/// `isUserSetupFailureClass(outputClass)`
#[must_use]
pub const fn is_user_setup_failure_class(output_class: LaunchOutputClass) -> bool {
    matches!(
        output_class,
        LaunchOutputClass::LoginRequired | LaunchOutputClass::BadConfiguration
    )
}

/// `isLaunchRetryPointless(outputClass)`
#[must_use]
pub const fn is_launch_retry_pointless(output_class: LaunchOutputClass) -> bool {
    is_user_setup_failure_class(output_class)
        || matches!(output_class, LaunchOutputClass::LineTooLong)
}

/// The sweep for agents that are gone ended it, so nobody stopped the agent.
fn is_retired_by_sweep(session: &ManagedSession) -> bool {
    session.intentional_exit.get() && session.override_exit_code.get() == Some(0)
}

/// `endedOnItsOwn(session)`
#[must_use]
pub fn ended_on_its_own(session: &ManagedSession) -> bool {
    !session.intentional_exit.get() || is_retired_by_sweep(session)
}

/// `exitFactTags(session)`
#[must_use]
pub fn exit_fact_tags(session: &ManagedSession) -> Tags {
    let mut tags = Tags::new();
    let code = session.exit_code.get();
    tags.put(
        "exit_code",
        code.map_or_else(|| "unknown".to_owned(), |code| code.to_string()),
    );
    tags.put(
        "exit_by",
        if is_retired_by_sweep(session) {
            "sweep"
        } else {
            "pty"
        },
    );
    tags
}

/// When the agent itself ended. The sweep comes a while after, so what was last printed is closer.
pub(super) fn agent_ended_at(session: &ManagedSession, agent_ran_at: f64, exited_at: f64) -> f64 {
    match session.last_output_at.get() {
        Some(last_output_at) if is_retired_by_sweep(session) && last_output_at >= agent_ran_at => {
            last_output_at.min(exited_at)
        }
        _ => exited_at,
    }
}

/// The seconds of `seconds_bucket` are too coarse here: it reads 124 s and 240 s alike.
const START_WAIT_BUCKETS: [(f64, &str); 4] = [
    (120_000.0, "under_120"),
    (150_000.0, "120_150"),
    (180_000.0, "150_180"),
    (240_000.0, "180_240"),
];

/// `startWaitTag(session)`: how long a start was waited on before it was judged.
pub(crate) fn start_wait_tag(session: &ManagedSession, now_ms: f64) -> &'static str {
    let elapsed_ms = now_ms - session.started_at_ms();
    if !elapsed_ms.is_finite() {
        return "unknown";
    }
    START_WAIT_BUCKETS
        .iter()
        .find(|(below, _)| elapsed_ms < *below)
        .map_or("over_240", |(_, label)| label)
}

/// `typedLineTag(session)`: how long the shell took to run the typed line.
pub(crate) fn typed_line_tag(session: &ManagedSession) -> &'static str {
    let started_at = session.started_at_ms();
    match session.agent_output_at.get() {
        Some(ran_at) if started_at.is_finite() => seconds_bucket((ran_at - started_at).max(0.0)),
        _ => "not_run",
    }
}
