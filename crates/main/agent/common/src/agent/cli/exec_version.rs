//! `exec-version.ts`: asking a CLI for its version.

use std::time::Duration;

use kangentic_shared_domain::utils::quote_cmd_executable;

use crate::Platform;
use crate::shared::child_env::{Environment, child_process_env};
use crate::utility_process::off_main_cli::OffMain;
use crate::utility_process::off_main_exec::{ExecError, ExecOptions, ExecOutput};

/// How long a CLI has to answer.
const VERSION_TIMEOUT: Duration = Duration::from_secs(5);

/// `VersionLaunch`: the program a CLI's own script starts, to ask without the script.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VersionLaunch {
    pub file: String,
    /// On top of this process's own.
    pub env: Environment,
}

/// How [`exec_version`] asks. What is missing is `--version`, 5 seconds, and the CLI itself.
#[derive(Debug, Clone, Copy, Default)]
pub struct VersionRequest<'a> {
    pub timeout: Option<Duration>,
    pub args: Option<&'a [String]>,
    pub launch: Option<&'a VersionLaunch>,
}

/// `execVersion(candidatePath, timeout, args, launch)`. On Windows a CLI can be a script, which only a shell
/// starts.
pub async fn exec_version(
    off_main: &OffMain,
    candidate_path: &str,
    request: VersionRequest<'_>,
    platform: Platform,
) -> Result<ExecOutput, ExecError> {
    let ask_for_version = ["--version".to_owned()];
    let args = request.args.unwrap_or(&ask_for_version);
    let options = ExecOptions {
        timeout: Some(request.timeout.unwrap_or(VERSION_TIMEOUT)),
        windows_hide: true,
        ..ExecOptions::default()
    };
    if let Some(launch) = request.launch {
        let own = launch.env.iter();
        let own = own.map(|(name, value)| (name.as_str(), Some(value.as_str())));
        let options = ExecOptions {
            env: Some(child_process_env(own)),
            ..options
        };
        return off_main.exec_file_async(&launch.file, args, options).await;
    }
    if platform.is_windows() {
        let line = format!(
            "{} {}",
            quote_cmd_executable(candidate_path),
            args.join(" ")
        );
        return off_main.exec_async(&line, options).await;
    }
    let options = ExecOptions {
        windows_hide: false,
        ..options
    };
    off_main
        .exec_file_async(candidate_path, args, options)
        .await
}

/// The cases of `tests/unit/exec-version.test.ts`.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::lock;
    use crate::process::fake::FakeProcesses;
    use crate::utility_process::off_main_exec::{ExecCommand, HostExecRequest};
    use std::sync::{Arc, Mutex};

    async fn asked(path: &str, request: VersionRequest<'_>, platform: Platform) -> HostExecRequest {
        let off_main = OffMain::new(Arc::new(FakeProcesses::default()), platform, None);
        let asked = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&asked);
        off_main.set_executor(Some(Arc::new(move |request, _budget| {
            lock(&seen).push(request);
            Box::pin(async { Ok(ExecOutput::default()) })
        })));
        exec_version(&off_main, path, request, platform)
            .await
            .unwrap();
        lock(&asked).pop().unwrap()
    }

    fn file(file: &str, args: &[&str]) -> ExecCommand {
        ExecCommand::File {
            file: file.to_owned(),
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
        }
    }

    #[tokio::test]
    async fn starts_the_launch_file_itself_on_each_platform() {
        let launch = VersionLaunch {
            file: r"C:\Tools\cli.exe".to_owned(),
            env: Environment::from([
                ("SOME_MODE".to_owned(), "1".to_owned()),
                ("CHROME_CRASHPAD_PIPE_NAME".to_owned(), "x".to_owned()),
            ]),
        };
        let args = ["dump-debug-info".to_owned()];
        for platform in [Platform::Windows, Platform::Linux] {
            let request = VersionRequest {
                timeout: Some(Duration::from_secs(7)),
                args: Some(&args),
                launch: Some(&launch),
            };
            let asked = asked(r"C:\Tools\oz.cmd", request, platform).await;
            assert_eq!(
                asked.command,
                file(r"C:\Tools\cli.exe", &["dump-debug-info"])
            );
            assert_eq!(asked.options.timeout, Some(Duration::from_secs(7)));
            assert!(asked.options.windows_hide);
            let env = asked.options.env.unwrap();
            assert_eq!(env.get("SOME_MODE").map(String::as_str), Some("1"));
            assert!(!env.contains_key("CHROME_CRASHPAD_PIPE_NAME"));
        }
        let request = VersionRequest {
            launch: Some(&launch),
            ..VersionRequest::default()
        };
        let asked = asked(r"C:\Tools\oz.cmd", request, Platform::Windows).await;
        assert_eq!(asked.command, file(r"C:\Tools\cli.exe", &["--version"]));
        assert_eq!(asked.options.timeout, Some(Duration::from_secs(5)));
    }

    #[tokio::test]
    async fn asks_through_a_shell_only_on_windows() {
        let request = VersionRequest::default();
        let on_windows = asked(
            r"C:\Program Files\Tool\tool.cmd",
            request,
            Platform::Windows,
        )
        .await;
        let line = r#""C:\Program Files\Tool\tool.cmd" --version"#;
        assert_eq!(on_windows.command, ExecCommand::Line(line.to_owned()));
        assert_eq!(on_windows.options.timeout, Some(Duration::from_secs(5)));
        assert!(on_windows.options.windows_hide);
        let args = ["-V".to_owned()];
        let request = VersionRequest {
            args: Some(&args),
            ..request
        };
        let on_linux = asked("/usr/local/bin/tool", request, Platform::Linux).await;
        assert_eq!(on_linux.command, file("/usr/local/bin/tool", &["-V"]));
        assert!(!on_linux.options.windows_hide);
    }
}
