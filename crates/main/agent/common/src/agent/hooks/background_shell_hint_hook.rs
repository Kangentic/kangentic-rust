//! `background-shell-hint-hook.ts`: the hook that tells an agent how to mark a server it left running.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::hook_utils::{AgentHook, HookCommandError, HookScript, HookShell, encode_hook_spec};
use crate::agent::prompt::directive_builders::BackgroundLaunchDirective;

/// Where the shell's id goes in a reply.
pub const BACKGROUND_SHELL_HINT_SHELL_ID: &str = "{{shellId}}";

pub const BACKGROUND_SHELL_HINT_TEXT: &str = concat!(
    "Kangentic keeps this task marked as working, and holds its column's turn-end automations, until ",
    "background shell {{shellId}} exits. If it is a server or watcher meant to keep running after your turn, ",
    "not work you are waiting on, call kangentic_mark_background_service with shellIds [\"{{shellId}}\"]."
);

/// `BackgroundShellHintSpec`: the first form of the spec, which names each field.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundShellHintSpec {
    pub tool_field: String,
    pub tools: Vec<String>,
    pub input_field: String,
    pub command_field: String,
    pub response_field: String,
    pub id_fields: Vec<String>,
    pub opt_out_flag: String,
    /// What the hook prints.
    pub reply: Value,
}

/// `BackgroundShellHintSpecV2`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BackgroundShellHintSpecV2 {
    pub launch: BackgroundLaunchDirective,
    pub reply: Value,
}

/// `buildBackgroundShellHintCommand(windowsShell, bridgePath, spec)`. The spec is one of the two above.
///
/// # Errors
/// When the shell cannot carry the program's path.
pub fn background_shell_hint_command(
    hook: &AgentHook,
    windows_shell: HookShell,
    spec: &impl Serialize,
) -> Result<String, HookCommandError> {
    hook.command(
        windows_shell,
        HookScript::BackgroundShellHint,
        &[encode_hook_spec(spec)],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Platform;
    use crate::agent::hooks::hook_utils::tests::{as_original, hook_on};
    use kangentic_port_fixtures::load;

    #[test]
    fn writes_the_command_as_the_original_but_for_the_program() {
        let hook = hook_on(Platform::Windows);
        for case in load(env!("CARGO_MANIFEST_DIR"), "background-hint-command") {
            let shell = case.argument(0);
            let command = if case.argument::<Value>(2).get("launch").is_some() {
                background_shell_hint_command(
                    &hook,
                    shell,
                    &case.argument::<BackgroundShellHintSpecV2>(2),
                )
            } else {
                background_shell_hint_command(
                    &hook,
                    shell,
                    &case.argument::<BackgroundShellHintSpec>(2),
                )
            };
            case.assert_result(&as_original(
                &hook,
                shell,
                HookScript::BackgroundShellHint,
                command,
            ));
        }
    }
}
