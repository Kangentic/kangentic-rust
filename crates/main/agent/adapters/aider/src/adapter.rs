//! `aider-adapter.ts`

use std::fmt;
use std::sync::Arc;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::agent_detector::{
    AgentDetector, AgentDetectorConfig, AgentInfo, DetectOptions, DetectionServices,
};
use kangentic_agent_common::agent::cli::cli_print::{
    CliRuns, CliStart, PromptVia, RunCliPrintOptions,
};
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, CliTarget, cli_path_for_target};
use kangentic_agent_common::agent::hooks::hook_utils::{AgentHook, HookScript};
use kangentic_agent_common::agent::hooks::wsl_hook_transport::{
    prepare_wsl_hook_transport, wsl_hook_event_command,
};
use kangentic_agent_common::shared::paths::{
    is_unix_like_shell, quote_arg, quote_multiline_arg, to_forward_slash,
};
use kangentic_agent_launch::accounts::{AccountSupportBase, KeyFileAccountSupport};
use kangentic_agent_launch::answer::run_cli_print_answer;
use kangentic_agent_launch::conversation::{MAX_PARSE_SOURCE_BYTES, TranscriptTailCache};
use kangentic_agent_launch::launch::standard_unix_fallback_paths;
use kangentic_agent_launch::prompt::{TemplateVars, interpolate_template};
use kangentic_shared_domain::js;
use kangentic_shared_domain::utils::is_bare_shell_token;
use kangentic_shared_types::{
    AgentCallUsage, AgentCapabilities, AgentPermissionEntry, AnswerCapabilities, ExitSequenceStep,
    Number, PermissionMode, StoredCliTarget, SubmissionContext, TranscriptUsage,
};

use super::capability_discovery::AiderCapabilityDiscovery;
use super::chat_history_markdown::{
    aider_model_display_name, is_bare_cost_line, parse_cost_report, parse_model_announcement,
    parse_tokens_report,
};
use super::command_injection_verifier::is_aider_command_submitted;
use super::history_paths::aider_history_path;
use super::session_history_parser::{locate_aider_history, parse_aider_history};
use super::transcript_parser::{aider_transcript_usage, parse_aider_transcript};
use crate::Machine;
use crate::launch::{
    AnswerError, AnswerOptions, ConfiguredModel, HistoryParse, ParsedTranscript,
    SettingsChangeSpec, SpawnCommandOptions,
};
use crate::shared::{filled, js_regex, lines_of};

/// What the adapter works with. The app makes these once for every agent.
#[derive(Clone)]
pub struct AiderServices {
    pub machine: Machine,
    pub detection: Arc<DetectionServices>,
    pub runs: Arc<CliRuns>,
    /// The program that tells the app a turn is over.
    pub hook: AgentHook,
    pub tails: Arc<TranscriptTailCache>,
}

/// Aider. It has no hooks of its own, and it calls one command when a turn is over.
pub struct AiderAdapter {
    services: AiderServices,
    detector: AgentDetector,
    capabilities: AiderCapabilityDiscovery,
}

impl fmt::Debug for AiderAdapter {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AiderAdapter")
            .finish_non_exhaustive()
    }
}

/// What the adapter says about itself.
impl AiderAdapter {
    pub const NAME: &'static str = "aider";
    pub const DISPLAY_NAME: &'static str = "Aider";
    pub const SESSION_TYPE: &'static str = "aider_agent";
    pub const PROCESS_NAMES: &'static [&'static str] = &["aider"];
    pub const HOOKS_RUN_NODE: bool = true;
    /// The app picks the id, which names the history file.
    pub const SUPPORTS_CALLER_SESSION_ID: bool = true;
    /// How the message of a resumed session reaches it: `resumePromptDelivery`.
    pub const RESUME_PROMPT_DELIVERY: &'static str = "command-line";
    pub const DEFAULT_PERMISSION: PermissionMode = PermissionMode::BypassPermissions;
    pub const SUPPORTS_WSL_CLI: bool = true;
    pub const REMOTE_CLI_NAME: &'static str = "aider";
    pub const REPORTS_TURN_END: bool = false;
    /// The history file is read whole each time it changes.
    pub const HISTORY_IS_FULL_REWRITE: bool = true;
    pub const TRANSCRIPT_HAS_TIMESTAMPS: bool = false;
    pub const CAN_ESCALATE_ON_VERIFICATION_FAILURE: bool = false;
    pub const REQUIRES_AGENT_SESSION_ID_FOR_VERIFICATION: bool = false;

    /// `permissions`
    #[must_use]
    pub fn permissions() -> Vec<AgentPermissionEntry> {
        let entry = |mode: PermissionMode, label: &str| AgentPermissionEntry {
            mode: mode.into(),
            label: label.to_owned(),
        };
        vec![
            entry(PermissionMode::Plan, "Ask (Read-Only Questions)"),
            entry(PermissionMode::Default, "Code (Confirm Changes)"),
            entry(PermissionMode::AcceptEdits, "Architect (Two-Model Design)"),
            entry(
                PermissionMode::BypassPermissions,
                "Auto Yes (Skip Confirmations)",
            ),
        ]
    }

    /// `accounts`: Aider signs in with the key of a model's provider.
    #[must_use]
    pub fn accounts() -> KeyFileAccountSupport {
        let key_env_vars = [
            "OPENAI_API_KEY",
            "ANTHROPIC_API_KEY",
            "OPENROUTER_API_KEY",
            "GEMINI_API_KEY",
            "DEEPSEEK_API_KEY",
            "AIDER_OPENAI_API_KEY",
            "AIDER_ANTHROPIC_API_KEY",
        ];
        KeyFileAccountSupport {
            base: AccountSupportBase {
                overriding_credential_env_vars: Vec::new(),
                is_usage_limit_failure: None,
                is_plan_refusal: None,
                usage_windows: None,
            },
            key_env_vars: key_env_vars.map(str::to_owned).into(),
            env_file_var: Some("AIDER_ENV_FILE".to_owned()),
        }
    }

    /// `answerCapabilities`
    #[must_use]
    pub const fn answer_capabilities() -> AnswerCapabilities {
        AnswerCapabilities {
            streaming: false,
            search: false,
            model: true,
            effort: false,
            default_effort: None,
        }
    }

    /// `getExitSequence()`
    #[must_use]
    pub fn exit_sequence() -> Vec<ExitSequenceStep> {
        ["\x03", "/exit\r"]
            .map(|keys| ExitSequenceStep::Keys(keys.to_owned()))
            .into()
    }

    /// `detectFirstOutput(data)`
    #[must_use]
    pub const fn detects_first_output(data: &str) -> bool {
        !data.is_empty()
    }

    /// `runtime.activity`: whether the terminal shows Aider's empty prompt, so it waits for the user.
    #[must_use]
    pub fn detects_idle(data: &str) -> bool {
        let clean = js_regex!(r"\x1b\[[0-9;]*[a-zA-Z]").replace_all(data, "");
        js_regex!(r"(?:^|\n)\s*(?:architect|ask|help|context)?>\s*$").is_match(&clean)
    }

    /// `runtime.sessionHistory.parse`
    #[must_use]
    pub fn parse_session_history(content: &str) -> HistoryParse {
        parse_aider_history(content)
    }

    /// `interpolateTemplate(template, variables)`
    #[must_use]
    pub fn interpolate_template(template: &str, variables: &TemplateVars) -> String {
        interpolate_template(template, variables)
    }

    /// `configuredModelFromCommand(command)`: the model the command was started with. What follows `--message` is
    /// the prompt.
    #[must_use]
    pub fn configured_model_from_command(command: &str) -> Option<ConfiguredModel> {
        let message = js_regex!(r"\s--message\s")
            .captures(command)
            .and_then(|found| found.get(0));
        let flags = message.map_or(command, |message| &command[..message.start()]);
        let found = js_regex!(r#"\s--model\s+(?:"([^"]+)"|'([^']+)'|(\S+))"#).captures(flags)?;
        let id = (1..=3).find_map(|group| found.get(group))?;
        let id = js::trim(id.as_str());
        (!id.is_empty()).then(|| ConfiguredModel {
            id: id.to_owned(),
            display_name: aider_model_display_name(id),
        })
    }

    /// `getInjectionSequence(spec)`: the commands that switch a running session. A value with a control character
    /// is left out, because it could send a second command.
    #[must_use]
    pub fn injection_sequence(spec: &SettingsChangeSpec) -> Vec<String> {
        let command = |name: &str, value: &Option<String>, changed: bool| {
            let value = filled(value.as_deref()).filter(|_| changed)?;
            let has_control_character = value.chars().any(|character| character.is_ascii_control());
            (!has_control_character).then(|| format!("{name} {value}"))
        };
        let model = command("/model", &spec.model, spec.model_changed);
        let effort = command("/reasoning-effort", &spec.effort, spec.effort_changed);
        model.into_iter().chain(effort).collect()
    }
}

impl AiderAdapter {
    #[must_use]
    pub fn new(services: AiderServices) -> Self {
        let machine = &services.machine;
        let fallback_paths =
            standard_unix_fallback_paths(&*machine.disk, machine.platform, &machine.home, "aider");
        let parse_version = |raw: &str| {
            let version = js_regex!(r"^aider\s+", "i").replace(raw, "");
            let version = js::trim(&version);
            (!version.is_empty()).then(|| version.to_owned())
        };
        let config = AgentDetectorConfig {
            fallback_paths,
            supports_wsl_cli: Self::SUPPORTS_WSL_CLI,
            ..AgentDetectorConfig::new("aider", Arc::new(parse_version))
        };
        let detection = &services.detection;
        Self {
            detector: AgentDetector::new(config, Arc::clone(detection)),
            capabilities: AiderCapabilityDiscovery::new(
                Arc::clone(&detection.off_main),
                Arc::clone(&detection.targets),
                machine.platform,
            ),
            services,
        }
    }

    /// `detect(overridePath, options)`
    pub async fn detect(
        &self,
        override_path: Option<&str>,
        options: DetectOptions,
    ) -> Arc<AgentInfo> {
        self.detector.detect(override_path, options).await
    }

    /// `invalidateDetectionCache()`
    pub fn invalidate_detection_cache(&self) {
        self.detector.invalidate_cache();
    }

    /// `discoverCapabilities(cliPath, forceRefresh)`
    pub async fn discover_capabilities(
        &self,
        cli_path: &str,
        force_refresh: bool,
    ) -> AgentCapabilities {
        self.capabilities.discover(cli_path, force_refresh).await
    }

    /// `remoteTranscriptFiles(options)`: the files of a conversation on a host, by their path here.
    #[must_use]
    pub fn remote_transcript_files(
        &self,
        agent_session_id: &str,
        cwd: &str,
        cli_target: &StoredCliTarget,
    ) -> Vec<String> {
        match cli_target {
            StoredCliTarget::StoredSshCliTarget(_) => {
                vec![aider_history_path(
                    cwd,
                    Some(agent_session_id),
                    self.services.machine.platform,
                )]
            }
            StoredCliTarget::StoredWslCliTarget(_) => Vec::new(),
        }
    }

    /// `buildCommand(options)`. Writes the hook script of a session whose Aider runs elsewhere.
    #[must_use]
    pub fn build_command(&self, options: &SpawnCommandOptions) -> String {
        let platform = self.services.machine.platform;
        let shell = options.shell.as_deref();
        let quote = |argument: &str| quote_arg(argument, shell, platform);
        let target = options.cli_target.as_ref();
        let place = target.map(CliTarget::place);

        let mut parts = vec![quote(
            target.map_or(options.agent_path.as_str(), CliTarget::linux_cli_path),
        )];
        let mut push =
            |arguments: &[&str]| parts.extend(arguments.iter().map(|part| (*part).to_owned()));
        if let Some(model) = filled(options.model.as_deref()) {
            push(&["--model", &quote(model)]);
        }
        if let Some(effort) = filled(options.effort.as_deref()) {
            push(&["--reasoning-effort", &quote(effort)]);
        }
        if let Some(session_id) = filled(options.session_id.as_deref()) {
            let history = aider_history_path(&options.cwd, Some(session_id), platform);
            let history = cli_path_for_target(&history, place, platform);
            push(&["--chat-history-file", &quote(&history)]);
        }
        if let Some(prompt) = filled(options.prompt.as_deref()) {
            let prompt = if self.is_unix_like(shell) {
                quote_multiline_arg(prompt, shell, platform)
            } else {
                quote_multiline_arg(&prompt.replace('"', "'"), shell, platform)
            };
            push(&["--message", &prompt]);
        }
        match options.permission_mode {
            PermissionMode::Plan | PermissionMode::DontAsk => push(&["--chat-mode", "ask"]),
            PermissionMode::AcceptEdits | PermissionMode::Auto => push(&["--architect"]),
            PermissionMode::BypassPermissions => push(&["--yes-always"]),
            PermissionMode::Default => {}
        }
        push(&["--no-auto-commits", "--no-suggest-shell-commands"]);
        if options.resume {
            push(&["--restore-chat-history"]);
        }
        if let Some(events_path) = filled(options.events_output_path.as_deref()) {
            let command = match place {
                Some(place) => self.wsl_notifications_command(events_path, place),
                None => self.notifications_command(events_path, shell),
            };
            if let Some(command) = command {
                push(&[
                    "--notifications",
                    "--notifications-command",
                    &quote(&command),
                ]);
            }
        }
        parts.join(" ")
    }

    /// Whether the shell that starts Aider reads quotes as sh does.
    fn is_unix_like(&self, shell: Option<&str>) -> bool {
        filled(shell).map_or(
            !self.services.machine.platform.is_windows(),
            is_unix_like_shell,
        )
    }

    /// `buildNotificationsCommand(...)`: what Aider runs when a turn is over, or `None` when no quoting carries a
    /// path through both shells. Aider hands it to `sh -c`, or to cmd on Windows.
    ///
    /// The original starts `node <script>`. This is the app's hook program, told which script it stands for.
    fn notifications_command(&self, events_path: &str, shell: Option<&str>) -> Option<String> {
        let inner_path = |path: &str| {
            if is_bare_shell_token(path) {
                Some(path.to_owned())
            } else if self.is_unix_like(shell) {
                // These three stay special inside double quotes.
                (!path.contains(['"', '$', '`'])).then(|| format!("\"{path}\""))
            } else if self.services.machine.platform.is_windows() {
                None
            } else {
                Some(format!("'{}'", path.replace('\'', r"'\''")))
            }
        };
        let program = inner_path(self.services.hook.program())?;
        let events_path = inner_path(&to_forward_slash(events_path))?;
        Some(format!(
            "{program} {} {events_path} idle",
            HookScript::Event
        ))
    }

    /// `buildWslNotificationsCommand(...)`
    fn wsl_notifications_command(&self, events_path: &str, place: &CliPlace) -> Option<String> {
        let Machine { disk, platform, .. } = &self.services.machine;
        match prepare_wsl_hook_transport(&**disk, &platform.dirname(events_path), *platform) {
            Ok(paths) => {
                let command = wsl_hook_event_command(&paths, place, "idle", &[], *platform);
                // The script reads its input, and Aider would hand it the terminal.
                Some(format!("{command} </dev/null"))
            }
            Err(error) => {
                tracing::warn!(
                    "[aider] Could not prepare the WSL hook transport; idle falls back to the prompt pattern: {error}"
                );
                None
            }
        }
    }

    /// `locateSessionHistoryFile(agentSessionId, cwd)`. Reads the disk.
    #[must_use]
    pub fn locate_session_history_file(&self, agent_session_id: &str, cwd: &str) -> Option<String> {
        locate_aider_history(&self.services.machine, agent_session_id, cwd)
    }

    /// `parseTranscript(agentSessionId, cwd)`. Reads the disk.
    #[must_use]
    pub fn parse_transcript(&self, agent_session_id: &str, cwd: &str) -> ParsedTranscript {
        parse_aider_transcript(
            &self.services.machine,
            agent_session_id,
            cwd,
            MAX_PARSE_SOURCE_BYTES,
        )
    }

    /// `transcriptUsage(input)`. Reads the disk.
    #[must_use]
    pub fn transcript_usage(
        &self,
        agent_session_id: Option<&str>,
        cwd: Option<&str>,
    ) -> Option<TranscriptUsage> {
        let (id, cwd) = (filled(agent_session_id)?, filled(cwd)?);
        aider_transcript_usage(&self.services.machine, id, cwd, MAX_PARSE_SOURCE_BYTES)
    }

    /// The verifier `getSubmissionVerifier('command-injection')` answers. Any other text has none, so this says
    /// no. Reads the disk.
    #[must_use]
    pub fn is_command_submitted(&self, context: &SubmissionContext) -> bool {
        is_aider_command_submitted(&self.services.machine, &self.services.tails, context)
    }

    /// `answerFromContext(prompt, cliPath, cwd, model, options)`
    ///
    /// # Errors
    /// When the distro of the CLI cannot be read, or the run gives no answer.
    pub async fn answer_from_context(
        &self,
        prompt: &str,
        cli_path: &str,
        cwd: &str,
        model: Option<&str>,
        options: AnswerOptions,
    ) -> Result<String, AnswerError> {
        let targets = &self.services.detection.targets;
        let target = targets.resolve_cli_target(Some(cli_path), true).await?;
        let platform = self.services.machine.platform;
        let run = answer_run(prompt, cli_path, cwd, model, options, target, platform);
        Ok(run_cli_print_answer(&self.services.runs, run).await?)
    }
}

/// The run that answers one question, with no change to the project and no history kept there.
fn answer_run(
    prompt: &str,
    cli_path: &str,
    cwd: &str,
    model: Option<&str>,
    options: AnswerOptions,
    target: Option<CliTarget>,
    platform: Platform,
) -> RunCliPrintOptions {
    let run_directory = options.run_directory.unwrap_or_else(|| cwd.to_owned());
    let place = target.as_ref().map(CliTarget::place);
    let history_file = |name: &str| {
        let path = platform.join(&[&run_directory, name]);
        match place {
            Some(_) => cli_path_for_target(&path, place, platform),
            None => path,
        }
    };
    let (chat_history, input_history) = (
        history_file(".aider.chat.history.md"),
        history_file(".aider.input.history"),
    );
    let mut args = vec![
        "--chat-mode",
        "ask",
        "--no-git",
        "--no-auto-commits",
        "--yes-always",
        "--no-pretty",
        "--no-stream",
        "--no-check-update",
        "--no-show-model-warnings",
        "--no-suggest-shell-commands",
        "--no-restore-chat-history",
        "--chat-history-file",
        &chat_history,
        "--input-history-file",
        &input_history,
    ];
    args.extend(
        filled(model)
            .into_iter()
            .flat_map(|model| ["--model", model]),
    );
    let args = args.into_iter().map(str::to_owned).collect();

    let on_usage = options.on_usage;
    RunCliPrintOptions {
        start: CliStart {
            cli_path: cli_path.to_owned(),
            args,
            cwd: cwd.to_owned(),
            cli_target: target,
            ..CliStart::default()
        },
        prompt: prompt.to_owned(),
        prompt_via: PromptVia::File {
            flag: "--message-file".to_owned(),
            directory: Some(run_directory),
        },
        extract_raw: Some(Box::new(move |stdout| {
            if let Some(on_usage) = on_usage
                && let Some(usage) = aider_answer_usage(stdout)
            {
                on_usage(usage);
            }
            Ok(extract_aider_answer(stdout))
        })),
        ..RunCliPrintOptions::default()
    }
}

/// The lines Aider prints before an answer, the answer, and the report after it.
struct AiderAnswerLayout<'text> {
    banner: Vec<&'text str>,
    answer: Vec<&'text str>,
    report: Vec<&'text str>,
}

fn layout_aider_answer(stdout: &str) -> AiderAnswerLayout<'_> {
    let banner = js_regex!(
        r"^(?:Aider v\d|(?:Main |Editor )?[Mm]odels?: .+ with .+ format|Weak model:|Git repo:|Repo-map:|Added .* to the chat|Warning:|Use \/help|https:\/\/aider\.chat)"
    );
    let tokens = js_regex!(r"^Tokens: .* sent, .* received");
    let mut lines: Vec<&str> = lines_of(stdout).collect();
    let is_banner = |line: &&str| js::trim(line).is_empty() || banner.is_match(js::trim(line));
    let mut answer = lines.split_off(lines.iter().take_while(|line| is_banner(line)).count());

    let mut end = answer.len();
    while let Some(last) = answer[..end].last().map(|line| js::trim(line)) {
        let follows_tokens = end >= 2 && tokens.is_match(js::trim(answer[end - 2]));
        if last.is_empty() || tokens.is_match(last) {
            end -= 1;
        } else if is_bare_cost_line(last) && follows_tokens {
            end -= 2;
        } else {
            break;
        }
    }
    let report = answer.split_off(end);
    AiderAnswerLayout {
        banner: lines,
        answer,
        report,
    }
}

/// `extractAiderAnswer(stdout)`: the answer alone.
#[must_use]
pub fn extract_aider_answer(stdout: &str) -> String {
    js::trim(&layout_aider_answer(stdout).answer.join("\n")).to_owned()
}

/// `aiderAnswerUsage(stdout)`: what the run cost, from the lines around the answer.
#[must_use]
pub fn aider_answer_usage(stdout: &str) -> Option<AgentCallUsage> {
    let AiderAnswerLayout { banner, report, .. } = layout_aider_answer(stdout);
    let model = banner
        .iter()
        .rev()
        .find_map(|line| parse_model_announcement(line));
    let report: Vec<&str> = report.into_iter().map(js::trim).collect();
    let report = report.into_iter().filter(|line| !line.is_empty());
    let report = report.collect::<Vec<_>>().join(" ");
    let tokens = parse_tokens_report(&report)?;
    Some(AgentCallUsage {
        model: model.map(str::to_owned),
        input_tokens: Number::new(tokens.sent),
        cache_creation_input_tokens: Number::new(tokens.cache_write),
        cache_read_input_tokens: Number::new(tokens.cache_hit),
        output_tokens: Number::new(tokens.received),
        cost_usd: parse_cost_report(&report).map(|cost| Number::new(cost.message_usd)),
    })
}

#[cfg(test)]
mod tests {
    use kangentic_agent_common::agent::cli::cli_target::WslCliPlace;

    use super::*;

    /// `answer-run-delivery.test.ts`: Aider asks without editing, from a message file, outside git.
    #[test]
    fn asks_without_editing() {
        let costs = Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = Arc::clone(&costs);
        let options = AnswerOptions {
            on_usage: Some(Box::new(move |usage| seen.lock().unwrap().push(usage))),
            ..AnswerOptions::default()
        };
        let run = answer_run(
            "THE PROMPT",
            "/bin/aider",
            "/scratch",
            Some("some-model"),
            options,
            None,
            Platform::Linux,
        );
        let expected = "--chat-mode ask --no-git --no-auto-commits --yes-always --no-pretty --no-stream \
             --no-check-update --no-show-model-warnings --no-suggest-shell-commands --no-restore-chat-history \
             --chat-history-file /scratch/.aider.chat.history.md --input-history-file /scratch/.aider.input.history \
             --model some-model";
        assert_eq!(run.start.args.join(" "), expected);
        assert!(matches!(
            &run.prompt_via,
            PromptVia::File { flag, directory: Some(folder) } if flag == "--message-file" && folder == "/scratch"
        ));

        let stdout = "Aider v0.86.1\nMain model: anthropic/claude-sonnet-4-5 with ask edit format, infinite output\n\n\
             Two tasks changed the renderer.\n\nTokens: 12k sent, 1.5k cache write, 3.1k cache hit, 40 received.\n\
             Cost: $0.0123 message, $0.0123 session.";
        let answer = run.extract_raw.unwrap()(stdout).unwrap();
        assert_eq!(answer, "Two tasks changed the renderer.");
        let costs = costs.lock().unwrap();
        assert_eq!(costs.len(), 1);
        assert_eq!(costs[0].input_tokens, 12_000.0);
        assert_eq!(costs[0].cost_usd, Some(Number::new(0.0123)));
    }

    /// An Aider on this computer gets the path as it is, and one in a distro the path the distro sees.
    #[test]
    fn keeps_its_files_in_the_run_folder() {
        let facts = serde_json::json!({
            "distro": "Ubuntu", "homeLinux": "/home/dev", "homeUnc": r"\\wsl.localhost\Ubuntu\home\dev",
            "uncRoot": r"\\wsl.localhost\Ubuntu", "interactivePath": "/usr/bin", "env": {}, "networkingMode": "nat",
        });
        let place = CliPlace::Wsl(WslCliPlace {
            distro: "Ubuntu".to_owned(),
            facts: serde_json::from_value(facts).unwrap(),
            linux_cli_path: None,
        });
        let in_distro = CliTarget::new(place, "/usr/bin/aider");
        for (target, folder) in [(None, r"C:\run\"), (Some(in_distro), "/mnt/c/run/")] {
            let options = AnswerOptions {
                run_directory: Some(r"C:\run".to_owned()),
                ..AnswerOptions::default()
            };
            let platform = Platform::Windows;
            let run = answer_run(
                "q",
                r"C:\aider.exe",
                r"C:\p",
                None,
                options,
                target,
                platform,
            );
            assert_eq!(run.start.cwd, r"C:\p");
            assert_eq!(
                run.start.args[11..],
                [
                    "--chat-history-file".to_owned(),
                    format!("{folder}.aider.chat.history.md"),
                    "--input-history-file".to_owned(),
                    format!("{folder}.aider.input.history"),
                ]
            );
        }
    }
}
