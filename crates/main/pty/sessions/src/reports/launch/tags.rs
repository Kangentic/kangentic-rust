//! The tags of a session's start, some of which take a look at the disk.

use std::cell::OnceCell;
use std::rc::Rc;

use kangentic_agent_common::agent::cli::cli_identity::CliIdentitySinceDetection;
use kangentic_agent_common::agent::cli::npm_shim_target::{
    BatchShimGiveUpDetail, NpmShims, ShimProgramState, batch_shim_environment_of,
    is_npm_shim_candidate, is_windows_batch_shim,
};
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_launch::hooks::HookNodeState;
use kangentic_agent_launch::launch::cli_version_tag;
use kangentic_analytics::analytics::run_state::Tags;
use kangentic_pty_lifecycle::launch_reports::LaunchPlace;
use kangentic_pty_output::process_tag::tag::parse_wsl_shell_spec;
use kangentic_shared_types::{OrUnknown, StringEnum};

use super::LaunchReporter;
use super::facts::{
    PutTag, agent_tag, attempt_of, filled, place_tag_of, runs_here, seconds_bucket, shell_label_of,
    start_path_of, yes_no,
};
use crate::registry::{LauncherPresence, ManagedSession};
use crate::reports::output_class::{
    LaunchOutputClass, TypedInput, classify_launch_output, launch_output_detail_tags,
};

/// `resumeEvidenceTagsOf(session)`: what was known of the conversation that the start went on with.
fn put_resume_evidence(tags: &mut Tags, session: &ManagedSession) {
    let Some(evidence) = session
        .resume_evidence
        .as_ref()
        .filter(|_| session.resuming)
    else {
        return;
    };
    tags.put("resume_turns", evidence.turns.as_str());
    tags.put("resume_agent_report", evidence.agent_report.as_str());
    tags.put("resume_transcript", evidence.transcript.as_str());
    tags.put("resume_cwd", evidence.cwd.as_str());
    let more = [
        ("resume_account", evidence.account.map(|word| word.as_str())),
        (
            "resume_transcript_folder",
            evidence.transcript_folder.map(|word| word.as_str()),
        ),
        (
            "resume_transcript_messages",
            evidence.transcript_messages.map(|word| word.as_str()),
        ),
        (
            "resume_gone_check",
            evidence.gone_check.map(|word| word.as_str()),
        ),
        (
            "resume_previous_end",
            evidence.previous_end.map(|word| word.as_str()),
        ),
    ];
    for (name, word) in more {
        if let Some(word) = word {
            tags.put(name, word);
        }
    }
}

/// `hookTrustTagsOf` and `folderTrustTagsOf`
pub(crate) fn put_trust(tags: &mut Tags, session: &ManagedSession) {
    if let Some(trust) = session.hook_trust {
        tags.put("hook_trust", trust.as_str());
    }
    if let Some(trust) = session.folder_trust {
        tags.put("folder_trust", trust.as_str());
    }
}

fn known_word<T: StringEnum>(value: Option<&OrUnknown<T>>) -> &str {
    match value {
        None => "none",
        Some(value) if value.known().is_some() => value.as_str(),
        Some(_) => "other",
    }
}

pub(super) const fn hook_node_word(state: HookNodeState) -> &'static str {
    match state {
        HookNodeState::Yes => "yes",
        HookNodeState::LoginShell => "login_shell",
        HookNodeState::No => "no",
        HookNodeState::Unknown => "unknown",
    }
}

/// `commandHeadKindTag(session)`
fn command_head_kind(session: &ManagedSession) -> &'static str {
    let Some(head) =
        filled(session.agent_cli_path.as_ref()).filter(|head| head.contains(['\\', '/']))
    else {
        return "unknown";
    };
    let ends_with = |extension: &str| {
        head.len()
            .checked_sub(extension.len())
            .and_then(|start| head.get(start..))
            .is_some_and(|end| end.eq_ignore_ascii_case(extension))
    };
    if is_windows_batch_shim(head) {
        "batch"
    } else if ends_with(".ps1") {
        "ps1"
    } else if ends_with(".exe") {
        "exe"
    } else {
        "other"
    }
}

/// `batchShimDetailTags(detail)`
pub(super) fn put_batch_shim_detail(tags: &mut Tags, detail: &BatchShimGiveUpDetail) {
    tags.put("batch_shim", detail.gave_up.as_str());
    let more = [
        ("batch_shim_shape", detail.shape.map(|word| word.as_str())),
        ("batch_shim_ps1", detail.ps1.map(|word| word.as_str())),
        ("shim_target", detail.target.map(|word| word.as_str())),
        (
            "shim_target_kind",
            detail.target_kind.map(|word| word.as_str()),
        ),
        (
            "batch_shim_variable",
            detail.variable.map(|word| word.as_str()),
        ),
        (
            "batch_shim_variable_name",
            detail.variable_name.map(|word| word.as_str()),
        ),
        (
            "batch_shim_arguments",
            detail.launcher_arguments.map(|word| word.as_str()),
        ),
        (
            "batch_shim_starts",
            detail.launcher_starts.map(|word| word.as_str()),
        ),
        (
            "batch_shim_lines",
            detail.launcher_lines.map(|word| word.as_str()),
        ),
    ];
    for (name, word) in more {
        if let Some(word) = word {
            tags.put(name, word);
        }
    }
}

fn shim_environment_of(session: &ManagedSession) -> Environment {
    let own: Option<Environment> = session.adapter_env.as_ref().map(|variables| {
        let texts = variables
            .iter()
            .map(|(name, value)| (name.clone(), value.0.clone()));
        texts.collect()
    });
    batch_shim_environment_of(own.as_ref())
}

impl LaunchReporter {
    /// `launcherTag(session)`
    #[must_use]
    pub fn launcher_tag(&self, session: &ManagedSession) -> LauncherPresence {
        match filled(session.launcher_path.as_ref()) {
            None => LauncherPresence::None,
            Some(launcher) if self.parts.main.files.exists(launcher) => LauncherPresence::Present,
            Some(_) => LauncherPresence::Missing,
        }
    }

    /// The agent's program, when this computer can look at it.
    fn checkable_cli_path_of<'session>(
        &self,
        session: &'session ManagedSession,
    ) -> Option<&'session str> {
        filled(session.agent_cli_path.as_ref()).filter(|path| {
            self.parts.platform.is_absolute(path) && parse_wsl_shell_spec(&session.shell).is_none()
        })
    }

    /// `launchTagsOf(session)`
    #[must_use]
    pub fn launch_tags_of(&self, session: &ManagedSession) -> Tags {
        let started_at = session.started_at_ms();
        let first_output_at = session.first_output_at.get();
        let cli_path = self.checkable_cli_path_of(session);
        let place = place_tag_of(session);

        let mut tags = Tags::new();
        put_resume_evidence(&mut tags, session);
        tags.put("agent", agent_tag(session.agent_name.as_deref()));
        tags.put(
            "agent_cli_version",
            cli_version_tag(session.agent_cli_version.as_deref()),
        );
        tags.put("place", place.as_str());
        tags.put("start_path", start_path_of(session));
        tags.put("shell", shell_label_of(&session.shell));
        tags.put("attempt", attempt_of(session.start_path));
        let launcher = session.launcher_at_end.get();
        tags.put(
            "launcher",
            launcher
                .unwrap_or_else(|| self.launcher_tag(session))
                .as_str(),
        );
        tags.put(
            "typed_route",
            session.typed_route.map_or("none", |route| route.as_str()),
        );
        let command_head = match cli_path {
            None => "unknown",
            Some(path) if self.parts.main.files.exists(path) => "present",
            Some(_) => "missing",
        };
        tags.put("command_head", command_head);
        tags.put("command_head_kind", command_head_kind(session));
        let since_detection = cli_path.map_or(CliIdentitySinceDetection::Unknown, |path| {
            self.parts.identities.since_detection(path)
        });
        let since_detection = match since_detection {
            CliIdentitySinceDetection::Same => "same",
            CliIdentitySinceDetection::Changed => "changed",
            CliIdentitySinceDetection::Unknown => "unknown",
        };
        tags.put("command_head_since_detection", since_detection);
        let shell_printed = match (session.agent_output_at.get(), first_output_at) {
            (Some(_), _) => "after_launch",
            (None, Some(_)) => "before_launch",
            (None, None) => "none",
        };
        tags.put("shell_printed", shell_printed);
        tags.put(
            "first_output_s",
            first_output_at.map_or("none", |at| seconds_bucket(at - started_at)),
        );
        tags.put("session_age_s", seconds_bucket(self.now_ms() - started_at));
        tags.put(
            "typed_line_bytes",
            session.typed_line_bytes.unwrap_or(0).to_string(),
        );
        tags.put("user_input", yes_no(session.has_user_input.get()));
        let is_ceiling = session.ready_ceiling_at.get().is_some();
        tags.put("overlay_ceiling", if is_ceiling { "tripped" } else { "no" });
        tags.put(
            "permission_mode",
            known_word(session.permission_mode.as_ref()),
        );
        tags.put("account_kind", known_word(session.account_kind.as_ref()));
        if session.hooks_run_node {
            // The app's own PATH says nothing of another place's.
            let node = session
                .node_on_path_at_spawn
                .filter(|_| place == LaunchPlace::Local);
            tags.put(
                "node_on_path",
                hook_node_word(node.unwrap_or(HookNodeState::Unknown)),
            );
        }
        put_trust(&mut tags, session);
        tags
    }

    /// `localShimHeadOf(session)`: the npm shim the agent was started through, when it is on this computer.
    fn local_shim_head_of<'session>(
        &self,
        session: &'session ManagedSession,
    ) -> Option<&'session str> {
        filled(session.agent_cli_path.as_ref()).filter(|head| {
            self.parts.platform.is_windows()
                && runs_here(session)
                && self.parts.platform.is_absolute(head)
                && is_npm_shim_candidate(head)
        })
    }

    /// `batchShimReportTagsOf(session)`
    pub(super) fn batch_shim_tags_of(&self, session: &ManagedSession) -> Tags {
        let mut tags = Tags::new();
        let Some(head) = self.local_shim_head_of(session) else {
            return tags;
        };
        let shims = NpmShims::new(&*self.parts.main.files, self.parts.platform);
        let detail = shims.batch_shim_give_up_detail_of(head, &shim_environment_of(session));
        let state = shims.shim_program_state_of(head);
        match detail {
            None => tags.put("batch_shim", "resolves"),
            // Nothing is known of a shim that is no batch file.
            Some(_) if state == ShimProgramState::Unknown && !is_windows_batch_shim(head) => {}
            Some(detail) => put_batch_shim_detail(&mut tags, &detail),
        }
        tags.put("shim_program_state", state.as_str());
        tags
    }

    /// `classifiedOutputOf(session, rawScrollback)`
    #[must_use]
    pub fn classified_output_of(
        &self,
        session: &ManagedSession,
        raw: &str,
    ) -> (LaunchOutputClass, Tags) {
        let programs: OnceCell<Rc<[String]>> = OnceCell::new();
        let shim_programs = || {
            let read = || match self.local_shim_head_of(session) {
                None => Rc::default(),
                Some(head) => NpmShims::new(&*self.parts.main.files, self.parts.platform)
                    .batch_shim_programs_of(head, &shim_environment_of(session))
                    .into(),
            };
            programs.get_or_init(read).clone()
        };
        let typed = TypedInput {
            typed_line: session.typed_line.as_deref(),
            typed_line_echo: session.typed_line_echo.as_deref(),
            command_head: session.agent_cli_path.as_deref(),
            user_typed: session.has_user_input.get(),
            on_host: filled(session.host_id.as_ref()).is_some(),
            shim_programs: Some(&shim_programs),
        };
        let agent = session.agent.as_deref();
        let resumed_id = session
            .agent_session_id
            .borrow()
            .clone()
            .filter(|_| session.resuming);
        let output_class = classify_launch_output(raw, agent, resumed_id.as_deref(), typed);
        let read_tags = launch_output_detail_tags(raw, output_class, agent, typed);
        (output_class, read_tags)
    }
}
