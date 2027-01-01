//! `shell-resolver.ts`: the shells of this computer, and the one a terminal gets when the user picked none.

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use kangentic_agent_common::agent::cli::cli_target::ReadEnvironment;
use kangentic_agent_common::agent::cli::which::ProgramLookup;
use kangentic_agent_common::shared::cached_singleton::CachedSingleton;
use kangentic_agent_common::shared::child_env::variable;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::off_main_exec::ExecOptions;
use kangentic_shared_domain::js;
use serde::Serialize;

use crate::Platform;

/// `ShellInfo`
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ShellInfo {
    pub name: String,
    pub path: String,
}

/// The name the settings show, and the program.
type Candidate = (&'static str, &'static str);

const WINDOWS_SHELLS: [Candidate; 4] = [
    ("PowerShell 7", "pwsh"),
    ("PowerShell 5", "powershell"),
    ("Git Bash", "bash"),
    ("Command Prompt", "cmd"),
];
const MAC_SHELLS: [Candidate; 5] = [
    ("zsh", "zsh"),
    ("bash", "bash"),
    ("fish", "fish"),
    ("nushell", "nu"),
    ("sh", "sh"),
];
const LINUX_SHELLS: [Candidate; 7] = [
    ("bash", "bash"),
    ("zsh", "zsh"),
    ("fish", "fish"),
    ("dash", "dash"),
    ("nushell", "nu"),
    ("ksh", "ksh"),
    ("sh", "sh"),
];

struct Probe {
    look_up: ProgramLookup,
    off_main: Arc<OffMain>,
    platform: Platform,
}

/// `ShellResolver`. The app keeps one, because the list it found once is kept with it.
pub struct ShellResolver {
    probe: Arc<Probe>,
    read_environment: ReadEnvironment,
    available: CachedSingleton<Vec<ShellInfo>, Infallible>,
}

impl ShellResolver {
    #[must_use]
    pub fn new(
        look_up: ProgramLookup,
        off_main: Arc<OffMain>,
        read_environment: ReadEnvironment,
        platform: Platform,
    ) -> Self {
        Self {
            probe: Arc::new(Probe {
                look_up,
                off_main,
                platform,
            }),
            read_environment,
            available: CachedSingleton::new(),
        }
    }

    /// `getAvailableShells()`: looked for once, however many ask.
    pub async fn available_shells(&self) -> Vec<ShellInfo> {
        let probe = Arc::clone(&self.probe);
        let build = async move || Ok(probe.compute_available_shells().await);
        match self.available.get(build, false).await {
            Ok(shells) => shells,
            Err(never) => match never {},
        }
    }

    /// `getDefaultShell()`
    pub async fn default_shell(&self) -> String {
        let platform = self.probe.platform;
        if platform.is_windows() {
            for program in ["pwsh", "powershell", "bash", "cmd"] {
                if let Some(path) = self.probe.find(program).await {
                    return path;
                }
            }
            return "cmd.exe".to_owned();
        }
        let environment = (self.read_environment)();
        if let Some(shell) =
            variable(&environment, "SHELL", platform).filter(|shell| !shell.is_empty())
        {
            return shell.to_owned();
        }
        let usual = if platform == Platform::MacOs {
            "zsh"
        } else {
            "bash"
        };
        let found = self.probe.find(usual).await;
        found.unwrap_or_else(|| "/bin/sh".to_owned())
    }
}

impl Probe {
    /// `which(program)`
    async fn find(&self, program: &str) -> Option<String> {
        (self.look_up)(program.to_owned()).await.into_iter().next()
    }

    async fn compute_available_shells(&self) -> Vec<ShellInfo> {
        let candidates: &[Candidate] = match self.platform {
            Platform::Windows => &WINDOWS_SHELLS,
            Platform::MacOs => &MAC_SHELLS,
            Platform::Linux => &LINUX_SHELLS,
        };
        let mut shells = Vec::new();
        for (name, program) in candidates {
            if let Some(path) = self.find(program).await {
                let name = (*name).to_owned();
                shells.push(ShellInfo { name, path });
            }
        }
        if self.platform.is_windows() {
            shells.extend(self.wsl_shells().await);
        }
        shells
    }

    /// One shell for each Linux in WSL. Docker's own are not for people.
    async fn wsl_shells(&self) -> Vec<ShellInfo> {
        let arguments = ["--list", "--quiet"].map(str::to_owned);
        let options = ExecOptions {
            timeout: Some(Duration::from_secs(5)),
            windows_hide: true,
            ..ExecOptions::default()
        };
        let Ok(output) = self
            .off_main
            .exec_file_async("wsl", &arguments, options)
            .await
        else {
            // A computer without WSL.
            return Vec::new();
        };
        // `wsl` prints UTF-16, which is read as UTF-8 and leaves a NUL in every character.
        let lines = output.stdout.split('\n').map(|line| line.replace('\0', ""));
        lines
            .filter_map(|line| {
                let distro = js::trim(&line);
                let listed = !distro.is_empty() && !distro.to_lowercase().starts_with("docker-");
                listed.then(|| ShellInfo {
                    name: format!("WSL: {distro}"),
                    path: format!("wsl -d {distro}"),
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    use futures_util::FutureExt;
    use kangentic_agent_common::agent::cli::which::which_all;
    use kangentic_agent_common::process::{
        Child, Processes, Signal, SignalError, SignalTarget, SpawnOptions,
    };
    use kangentic_agent_common::shared::child_env::Environment;
    use kangentic_agent_common::utility_process::off_main_exec::{
        ExecCommand, ExecError, ExecOutput,
    };
    use serde_json::{Value, json};

    use super::*;
    use crate::testing::disk::MemoryDisk;

    struct NoProcesses;

    impl Processes for NoProcesses {
        fn spawn(&self, command: &str, _args: &[String], _options: &SpawnOptions) -> Child {
            panic!("{command} was started here")
        }

        fn signal(
            &self,
            _target: SignalTarget,
            _signal: Option<Signal>,
        ) -> Result<(), SignalError> {
            panic!("a process was signaled")
        }
    }

    type Asked = Arc<Mutex<Vec<Value>>>;

    fn resolver(
        files: &BTreeMap<String, String>,
        path: &'static str,
        wsl: Option<String>,
        environment: Environment,
        platform: Platform,
    ) -> (ShellResolver, Asked) {
        let files = Arc::new(MemoryDisk::new(files));
        let look_up: ProgramLookup = Arc::new(move |program| {
            let extensions = Some(".EXE;.CMD");
            let found = which_all(
                &*files,
                &program,
                Some(path),
                extensions,
                r"C:\here",
                platform,
            );
            async move { found }.boxed()
        });
        let off_main = OffMain::new(Arc::new(NoProcesses), platform, None);
        let asked = Asked::default();
        let log = Arc::clone(&asked);
        off_main.set_executor(Some(Arc::new(move |request, _| {
            let ExecCommand::File { file, args } = request.command else {
                panic!("a line of the shell")
            };
            log.lock().unwrap().push(json!({
                "kind": "execFile",
                "file": file,
                "args": args,
                "timeout": request.options.timeout.map(|timeout| timeout.as_millis()),
                "windowsHide": request.options.windows_hide,
            }));
            let stdout = wsl.clone().ok_or(ExecError::Other("no wsl".to_owned()));
            let answer = stdout.map(|stdout| ExecOutput {
                stdout,
                stderr: String::new(),
            });
            async move { answer }.boxed()
        })));
        let read_environment: ReadEnvironment = Arc::new(move || environment.clone());
        let resolver = ShellResolver::new(look_up, Arc::new(off_main), read_environment, platform);
        (resolver, asked)
    }

    #[tokio::test]
    async fn finds_the_shells_of_windows_as_the_original() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "shells-win32") {
            let (resolver, asked) = resolver(
                case.files(),
                r"C:\bin;C:\more",
                case.argument(1),
                Environment::new(),
                Platform::Windows,
            );
            let available = resolver.available_shells().await;
            assert_eq!(resolver.available_shells().await, available);
            let fallback = resolver.default_shell().await;
            let asked = asked.lock().unwrap().clone();
            case.assert_returns(
                &json!({ "available": available, "asked": asked, "fallback": fallback }),
            );
        }
    }

    /// `which` picks its rules when it is loaded, so the recorder on Windows has none for these.
    #[tokio::test]
    async fn finds_the_shells_of_macos_and_linux_and_never_asks_for_wsl() {
        let programs = ["bash", "zsh", "fish", "dash", "nu", "ksh", "sh", "pwsh"];
        let files = programs.map(|program| (format!("/usr/bin/{program}"), String::new()));
        let files = BTreeMap::from(files);
        let expected = [
            (
                Platform::MacOs,
                "zsh=zsh bash=bash fish=fish nushell=nu sh=sh",
            ),
            (
                Platform::Linux,
                "bash=bash zsh=zsh fish=fish dash=dash nushell=nu ksh=ksh sh=sh",
            ),
        ];
        for (platform, expected) in expected {
            let wsl = Some("Ubuntu".to_owned());
            let (resolver, asked) = resolver(&files, "/usr/bin", wsl, Environment::new(), platform);
            let shells = resolver.available_shells().await;
            let shells = shells
                .iter()
                .map(|shell| format!("{}={}", shell.name, shell.path.replace("/usr/bin/", "")));
            assert_eq!(shells.collect::<Vec<_>>().join(" "), expected);
            assert!(asked.lock().unwrap().is_empty());
        }
    }

    #[tokio::test]
    async fn takes_the_users_shell_then_the_usual_one() {
        let files = ["/bin/bash", "/bin/zsh"].map(|path| (path.to_owned(), String::new()));
        let files = BTreeMap::from(files);
        let named = |shell: &str| Environment::from_iter([("SHELL".to_owned(), shell.to_owned())]);
        let cases = [
            (Platform::Linux, named("/opt/fish"), "/bin", "/opt/fish"),
            (Platform::Linux, named(""), "/bin", "/bin/bash"),
            (Platform::MacOs, Environment::new(), "/bin", "/bin/zsh"),
            (Platform::Linux, Environment::new(), "/none", "/bin/sh"),
        ];
        for (platform, environment, path, expected) in cases {
            let (resolver, _) = resolver(&files, path, None, environment, platform);
            assert_eq!(resolver.default_shell().await, expected);
        }
    }
}
