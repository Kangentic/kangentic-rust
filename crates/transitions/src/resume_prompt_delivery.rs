//! Whether the message an agent opens on goes on its command line, or is typed once it runs.

use kangentic_agent_common::Platform;
use kangentic_agent_common::shared::paths::quote_arg_keeps_newlines;
use kangentic_agent_launch::launch::ShimLaunchStrategy;
use kangentic_agent_launch::prompt::command_line_length;

use crate::agent::{Agent, ResumePromptDelivery};

/// The longest message a resume's command line carries.
pub const RESUME_PROMPT_COMMAND_LINE_CAP: usize = 6_000;

/// Room on a command line for all but the message.
pub const COMMAND_LINE_RESERVE: usize = 2_500;

/// What the terminals know of a command line: `src/main/pty/spawn/typed-launch.ts` and
/// `src/main/pty/slash-command.ts`.
pub trait CommandLineRules {
    /// `commandLineLimit`: the longest command line, where the system has such a limit.
    fn command_line_limit(&self, program: &str, shell: &str, platform: Platform) -> Option<usize>;

    /// `launchRunsOnLinux`
    fn launch_runs_on_linux(&self, shell: &str, platform: Platform) -> bool;

    /// `LINUX_ARGUMENT_BYTE_LIMIT`
    fn linux_argument_byte_limit(&self) -> usize;

    /// `isSlashCommand`
    fn is_slash_command(&self, message: &str) -> bool;
}

/// What a start leaves to be typed: the message it opens on, then the one it could not send.
#[must_use]
pub fn text_left_to_type(typed_opening: Option<&str>, unsent_prompt: Option<&str>) -> Option<String> {
    let has_text = |piece: &&str| !kangentic_shared_domain::js::trim(piece).is_empty();
    let pieces: Vec<&str> = [typed_opening, unsent_prompt]
        .into_iter()
        .flatten()
        .filter(has_text)
        .collect();
    (!pieces.is_empty()).then(|| pieces.join("\n\n"))
}

#[must_use]
pub fn resume_prompt_rides_command_line(
    delivery: ResumePromptDelivery,
    prompt: &str,
    launch_strategy: ShimLaunchStrategy,
    shell: Option<&str>,
) -> bool {
    if delivery != ResumePromptDelivery::CommandLine {
        return false;
    }
    let loses_line_breaks =
        launch_strategy == ShimLaunchStrategy::FlattenedPrompt || !quote_arg_keeps_newlines(shell);
    if prompt.contains(['\r', '\n']) && loses_line_breaks {
        return false;
    }
    // The CLI would read it as an option.
    !prompt.starts_with('-') && command_line_length(prompt) <= RESUME_PROMPT_COMMAND_LINE_CAP
}

/// What the message takes in the quotes of a Linux shell.
fn quoted_prompt_bytes(prompt: &str) -> usize {
    let apostrophes = prompt.matches('\'').count();
    let escaped = prompt.matches(['"', '\\', '\n']).count();
    prompt.len() + apostrophes * 3 + escaped
}

/// Whether the command line has room for the message a new conversation opens on.
#[must_use]
pub fn fresh_prompt_rides_command_line(
    rules: &dyn CommandLineRules,
    prompt: &str,
    agent_path: &str,
    shell: &str,
    platform: Platform,
) -> bool {
    if rules.launch_runs_on_linux(shell, platform) {
        return quoted_prompt_bytes(prompt) + COMMAND_LINE_RESERVE <= rules.linux_argument_byte_limit();
    }
    let Some(limit) = rules.command_line_limit(agent_path, shell, platform) else {
        return true;
    };
    let quotes = prompt.matches('"').count();
    command_line_length(prompt) + quotes + COMMAND_LINE_RESERVE <= limit
}

/// Whether the message can be typed when the command line cannot take it. `may_be_typed` says that a new
/// conversation shows an input box to type into. A slash command is not typed into one.
#[must_use]
pub fn prompt_may_be_typed_instead(
    rules: &dyn CommandLineRules,
    prompt: &str,
    resuming: bool,
    may_be_typed: bool,
) -> bool {
    resuming || (may_be_typed && !rules.is_slash_command(prompt))
}

/// An agent's start, as far as it decides how a message gets there.
#[derive(Debug, Clone, Copy)]
pub struct PromptLaunch<'a> {
    pub agent_path: &'a str,
    pub shell: &'a str,
    pub launch_strategy: ShimLaunchStrategy,
    /// See [`prompt_may_be_typed_instead`].
    pub may_be_typed: bool,
    /// The agent runs on an SSH host, which counts as Linux.
    pub on_host: bool,
    /// The system of this computer.
    pub platform: Platform,
}

/// Whether the message a new conversation opens on is typed because the command line has no room for it.
#[must_use]
pub fn fresh_prompt_typed_for_length(
    rules: &dyn CommandLineRules,
    prompt: &str,
    launch: &PromptLaunch<'_>,
) -> bool {
    let platform = if launch.on_host {
        Platform::Linux
    } else {
        launch.platform
    };
    prompt_may_be_typed_instead(rules, prompt, false, launch.may_be_typed)
        && !fresh_prompt_rides_command_line(rules, prompt, launch.agent_path, launch.shell, platform)
}

/// Whether the message goes on the command line of this start.
#[must_use]
pub fn prompt_rides_command_line(
    rules: &dyn CommandLineRules,
    agent: &dyn Agent,
    prompt: &str,
    resuming: bool,
    launch: &PromptLaunch<'_>,
) -> bool {
    if resuming {
        let delivery = agent.resume_prompt_delivery();
        return resume_prompt_rides_command_line(
            delivery,
            prompt,
            launch.launch_strategy,
            Some(launch.shell),
        );
    }
    !agent.types_fresh_prompt() && !fresh_prompt_typed_for_length(rules, prompt, launch)
}
