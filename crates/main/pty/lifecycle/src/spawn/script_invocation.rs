//! `script-invocation.ts`: how a shell runs a whole script, such as a project's Stop script.

use kangentic_pty_output::process_tag::tag::parse_wsl_shell_spec;
use kangentic_shared_domain::utils::{is_cmd_shell, is_powershell_shell};
use serde::Serialize;

use super::pty_spawn::{ShellInvocation, resolve_shell_args};

/// PowerShell ends with 0 after a program that failed, unless the script says otherwise.
const POWERSHELL_EXIT_CODE_PROPAGATION: &str =
    "\nif ($null -ne $LASTEXITCODE) { exit $LASTEXITCODE }";

/// A program with its arguments.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScriptInvocation {
    #[serde(flatten)]
    pub shell: ShellInvocation,
    /// On Windows the arguments go to the program as they are, with nothing quoted again.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub windows_verbatim_arguments: bool,
}

/// `resolveScriptInvocation(shell, script)`
#[must_use]
pub fn resolve_script_invocation(shell: &str, script: &str) -> ScriptInvocation {
    let shell_name = shell.to_lowercase();
    let with = |arguments: &[&str]| ScriptInvocation {
        shell: ShellInvocation {
            exe: shell.to_owned(),
            args: arguments
                .iter()
                .map(|&argument| argument.to_owned())
                .collect(),
        },
        windows_verbatim_arguments: false,
    };
    if parse_wsl_shell_spec(shell).is_some() {
        let mut shell = resolve_shell_args(shell);
        shell
            .args
            .extend(["--", "bash", "-lc", script].map(str::to_owned));
        return ScriptInvocation {
            shell,
            windows_verbatim_arguments: false,
        };
    }
    if is_cmd_shell(&shell_name) {
        return ScriptInvocation {
            windows_verbatim_arguments: true,
            ..with(&["/d", "/s", "/c", &format!("\"{script}\"")])
        };
    }
    if is_powershell_shell(&shell_name) {
        let script = format!("{script}{POWERSHELL_EXIT_CODE_PROPAGATION}");
        return with(&["-NoLogo", "-NoProfile", "-Command", &script]);
    }
    with(&["-c", script])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_a_script_as_the_original() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "script-invocation") {
            let (shell, script): (String, String) = (case.argument(0), case.argument(1));
            case.assert_returns(&resolve_script_invocation(&shell, &script));
        }
    }
}
