//! The environment of the user's own shell (`shell-env.ts`).
//!
//! An app that macOS or a Linux desktop starts gets a short `PATH`, without the folders the user's shell adds. Agents
//! live in those. So the app starts that shell once and reads what it sets.

use std::collections::HashSet;
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_common::utility_process::off_main_exec::{ExecError, ExecOptions, ExecOutput};
use kangentic_pty_lifecycle::spawn::shell_launch::{ShellLaunchTarget, resolve_shell_launch};
use kangentic_shared_domain::js;

const START_MARKER: &str = "___KANGENTIC_ENV_BEGIN___";
const END_MARKER: &str = "___KANGENTIC_ENV_END___";
const SHELL_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_OUTPUT: usize = 10 * 1024 * 1024;

/// What the shell had.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShellEnv {
    /// The new `PATH` of this process, when it changes. The original sets it itself.
    pub path: Option<String>,
    /// The variables asked for that the shell sets.
    pub variables: IndexMap<String, String>,
}

/// `restoreShellEnv(variables)`. `environment` is this process's own. `run` starts a program with exactly the
/// environment in its options, and ends it after their time.
pub async fn restore_shell_env<Run>(
    variables: &[&str],
    environment: &Environment,
    platform: Platform,
    find_helper: impl FnOnce() -> Option<String>,
    run: impl FnOnce(String, Vec<String>, ExecOptions) -> Run,
) -> ShellEnv
where
    Run: Future<Output = Result<ExecOutput, ExecError>>,
{
    let nothing = ShellEnv::default();
    let own = |name: &str| environment.get(name).map(String::as_str);
    if platform.is_windows() || own("KANGENTIC_SHELL_ENV") == Some("off") {
        return nothing;
    }
    let default_shell = if platform == Platform::MacOs {
        "/bin/zsh"
    } else {
        "/bin/bash"
    };
    let shell = own("SHELL")
        .filter(|shell| !shell.is_empty())
        .unwrap_or(default_shell);
    let arguments = ["-ilc".to_owned(), shell_command()];
    let launch = resolve_shell_launch(
        ShellLaunchTarget::Program {
            file: shell,
            args: &arguments,
        },
        platform,
        find_helper,
    );
    let options = ExecOptions {
        cwd: None,
        env: Some(Environment::from_iter(
            [("DISABLE_AUTO_UPDATE", "true"), ("TERM", "dumb")]
                .map(|(name, value)| (name.to_owned(), value.to_owned())),
        )),
        timeout: Some(SHELL_TIMEOUT),
        max_buffer: Some(MAX_OUTPUT),
        windows_hide: true,
    };
    let printed = match run(launch.file, launch.args, options).await {
        Ok(output) => output.stdout,
        Err(error) => {
            tracing::warn!(
                "[shell-env] Failed to spawn {shell} -ilc. Agent detection will rely on fallback paths; configure \
                 an explicit cliPath in Settings if your CLI is installed in a non-standard location. Error: {error}"
            );
            return nothing;
        }
    };
    let Some(shell_path) = parse_path_from_env_dump(&printed) else {
        tracing::warn!(
            "[shell-env] {shell} ran but stdout did not contain our delimiter markers. Likely cause: an rc file \
             errored before the probe command ran, or stdout was redirected. Falling back to pre-existing PATH."
        );
        return nothing;
    };
    let mut path = None;
    if shell_path.is_empty() {
        tracing::warn!(
            "[shell-env] {shell} env dump had no PATH entry; leaving process.env.PATH unchanged"
        );
    } else {
        let before = own("PATH").unwrap_or_default();
        let merged = merge_path_segments(before, shell_path);
        if merged != before {
            let count = |path: &str| {
                path.split(':')
                    .filter(|segment| !segment.is_empty())
                    .count()
            };
            let added = count(&merged).saturating_sub(count(before));
            tracing::info!("[shell-env] PATH restored from {shell} (added {added} segments)");
            path = Some(merged);
        }
    }
    ShellEnv {
        path,
        variables: parse_variables_from_env_dump(&printed, variables).unwrap_or_default(),
    }
}

/// Prints the environment between two marks. A shell's own files print things of theirs before and after.
fn shell_command() -> String {
    format!(
        "/usr/bin/printf '%s' '{START_MARKER}'; /usr/bin/env; /usr/bin/printf '%s' '{END_MARKER}'"
    )
}

fn env_block_of(printed: &str) -> Option<&str> {
    let (_, rest) = printed.split_once(START_MARKER)?;
    rest.split_once(END_MARKER).map(|(block, _)| block)
}

/// `parsePathFromEnvDump(stdout)`: empty without a `PATH`, and `None` without the marks.
#[must_use]
pub fn parse_path_from_env_dump(printed: &str) -> Option<&str> {
    let mut lines = env_block_of(printed)?.split('\n');
    Some(
        lines
            .find_map(|line| line.strip_prefix("PATH="))
            .map_or("", js::trim),
    )
}

/// `parseVariablesFromEnvDump(stdout, names)`. Of a name that is there twice the first value counts, and an empty one
/// is none.
#[must_use]
pub fn parse_variables_from_env_dump(
    printed: &str,
    names: &[&str],
) -> Option<IndexMap<String, String>> {
    let mut values = IndexMap::new();
    for line in env_block_of(printed)?.split('\n') {
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        let value = js::trim(value);
        if !name.is_empty()
            && !value.is_empty()
            && names.contains(&name)
            && !values.contains_key(name)
        {
            values.insert(name.to_owned(), value.to_owned());
        }
    }
    Some(values)
}

/// `mergePathSegments(existing, shellPath)`: the folders of both, each once, the process's own first.
#[must_use]
pub fn merge_path_segments(existing: &str, shell_path: &str) -> String {
    let mut seen = HashSet::new();
    let segments: Vec<&str> = existing
        .split(':')
        .chain(shell_path.split(':'))
        .filter(|segment| !segment.is_empty() && seen.insert(*segment))
        .collect();
    segments.join(":")
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::FutureExt as _;
    use kangentic_agent_common::utility_process::off_main_exec::ExecFailure;
    use kangentic_port_fixtures::load;
    use serde_json::{Value, json};
    use std::cell::RefCell;

    #[test]
    fn reads_what_the_shell_printed_as_the_original() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "env-dump") {
            let printed: String = case.argument(0);
            let names: Vec<String> = case.argument(1);
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            case.assert_returns(&json!([
                parse_path_from_env_dump(&printed),
                parse_variables_from_env_dump(&printed, &names),
            ]));
        }
        for case in load(env!("CARGO_MANIFEST_DIR"), "merge-path") {
            case.assert_returns(&merge_path_segments(
                &case.argument::<String>(0),
                &case.argument::<String>(1),
            ));
        }
    }

    fn own(pairs: &[(&str, &str)]) -> Environment {
        pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect()
    }

    fn dump(lines: &str) -> Result<ExecOutput, ExecError> {
        Ok(ExecOutput {
            stdout: format!("Welcome\n{START_MARKER}{lines}\n{END_MARKER}bye"),
            stderr: String::new(),
        })
    }

    struct Ran {
        env: ShellEnv,
        started: Option<(String, Vec<String>, ExecOptions)>,
    }

    fn restore(
        platform: Platform,
        environment: &Environment,
        helper: Option<&str>,
        printed: Result<ExecOutput, ExecError>,
    ) -> Ran {
        let started = RefCell::new(None);
        let env = restore_shell_env(
            &["AGENT_HOME"],
            environment,
            platform,
            || helper.map(str::to_owned),
            |file, args, options| {
                started.replace(Some((file, args, options)));
                std::future::ready(printed)
            },
        )
        .now_or_never()
        .unwrap();
        Ran {
            env,
            started: started.into_inner(),
        }
    }

    // runs-here: a closure answers in the place of the shell.
    #[test]
    fn adds_the_folders_of_the_shell_to_the_path() {
        let environment = own(&[("PATH", "/usr/bin:/bin"), ("SHELL", "/bin/fish")]);
        let printed = dump("AGENT_HOME=/home/dev/agent\nPATH=/opt/homebrew/bin:/usr/bin");
        let ran = restore(Platform::Linux, &environment, Some("/helper"), printed);
        assert_eq!(
            ran.env.path.as_deref(),
            Some("/usr/bin:/bin:/opt/homebrew/bin")
        );
        assert_eq!(ran.env.variables["AGENT_HOME"], "/home/dev/agent");

        let (file, args, options) = ran.started.unwrap();
        assert_eq!(file, "/bin/fish");
        assert_eq!(args[0], "-ilc");
        assert_eq!(options.timeout, Some(SHELL_TIMEOUT));
        // Nothing of this process, so that the shell starts as it does for the user.
        assert_eq!(
            options.env.unwrap(),
            own(&[("DISABLE_AUTO_UPDATE", "true"), ("TERM", "dumb")])
        );
    }

    // runs-here: a closure answers in the place of the shell.
    #[test]
    fn starts_the_shell_through_the_helper_on_macos() {
        let environment = own(&[("SHELL", "")]);
        let ran = restore(
            Platform::MacOs,
            &environment,
            Some("/helper"),
            dump("PATH=/bin"),
        );
        let (file, args, _) = ran.started.unwrap();
        assert_eq!((file.as_str(), args[1].as_str()), ("/helper", "/bin/zsh"));
        assert_eq!(ran.env.path.as_deref(), Some("/bin"));

        let ran = restore(Platform::Linux, &environment, None, dump("PATH=/bin"));
        assert_eq!(ran.started.unwrap().0, "/bin/bash");
    }

    // runs-here: a closure answers in the place of the shell.
    #[test]
    fn starts_nothing_on_windows_or_when_it_is_off() {
        let off = own(&[("KANGENTIC_SHELL_ENV", "off")]);
        for (platform, environment) in [
            (Platform::Windows, Environment::new()),
            (Platform::MacOs, off.clone()),
            (Platform::Linux, off),
        ] {
            let ran = restore(platform, &environment, None, dump("PATH=/bin"));
            assert!(ran.started.is_none());
            assert_eq!(ran.env, ShellEnv::default());
        }
    }

    // runs-here: a closure answers in the place of the shell.
    #[test]
    fn keeps_the_path_when_the_shell_gives_none() {
        let environment = own(&[("PATH", "/usr/bin")]);
        let failed = ExecError::Failed(Box::new(ExecFailure {
            message: "Command failed".to_owned(),
            code: None,
            exit_code: Some(1),
            killed: false,
            signal: None,
            stdout: String::new(),
            stderr: String::new(),
            cmd: None,
        }));
        let unmarked = Ok(ExecOutput {
            stdout: "PATH=/bin".to_owned(),
            stderr: String::new(),
        });
        for printed in [Err(failed), unmarked, dump("PATH=/usr/bin")] {
            let ran = restore(Platform::Linux, &environment, None, printed);
            assert_eq!(ran.env, ShellEnv::default());
        }
        // The variables still count when there is no PATH.
        let ran = restore(Platform::Linux, &environment, None, dump("AGENT_HOME=/a"));
        assert_eq!(ran.env.path, None);
        assert_eq!(
            json!(ran.env.variables),
            json!({ "AGENT_HOME": "/a" }) as Value
        );
    }

    #[test]
    fn asks_the_shell_as_the_original() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "env-dump-command") {
            case.assert_returns(&shell_command());
        }
    }
}
