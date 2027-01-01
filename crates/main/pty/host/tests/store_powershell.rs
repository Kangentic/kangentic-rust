//! Better than the original: a shell from the Microsoft Store is found. `WindowsApps` holds an alias for it, not a program.
//! Node refuses to say what that is, so 0.74.0 leaves PowerShell 7 out and takes the older one. Rust answers for the alias
//! itself. This looks at the real aliases of this computer, because a made-up disk would only repeat what we believe.
//!
//! A preview cannot show it. It leaves programs of the Store out, because they do not end with it.
#![cfg(windows)]

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::which::{look_up_on_path, which_all};
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::process::SystemProcesses;
use kangentic_agent_common::shared::child_env::{Environment, process_environment};
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_pty_host::core::terminal::{StartedTerminal, TerminalStart, TerminalStarter};
use kangentic_pty_host::protocol::RawArguments;
use kangentic_pty_host::system_terminals::SystemTerminals;
use kangentic_pty_lifecycle::spawn::shell_resolver::ShellResolver;
use tokio::task::LocalSet;
use tokio::time::timeout;

/// Far more than a shell needs, which is 3 seconds at the most for the first one of a computer. Once on Windows that one
/// gave no prompt for 30 seconds.
const LIMIT: Duration = Duration::from_secs(150);

fn folder_of_aliases() -> Option<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA")?;
    Some(PathBuf::from(local).join(r"Microsoft\WindowsApps"))
}

#[test]
fn every_alias_of_the_store_is_found() {
    let Some(folder) = folder_of_aliases() else {
        return;
    };
    let path = folder.to_str().unwrap();
    for entry in std::fs::read_dir(&folder).into_iter().flatten() {
        let alias = entry.unwrap().path();
        if alias.extension().is_none_or(|extension| extension != "exe") {
            continue;
        }
        let name = alias.file_stem().unwrap().to_str().unwrap();
        let found = which_all(
            &SystemFiles,
            name,
            Some(path),
            Some(".EXE"),
            r"C:\",
            Platform::Windows,
        );
        assert!(!found.is_empty(), "{} is not found", alias.display());
    }
}

/// Of the places that can hold a PowerShell 7 only the folder of the aliases is on the path here, so a second one of this
/// computer does not count.
// runs-here: PowerShell prints its version, and ends by itself.
#[tokio::test]
async fn powershell_of_the_store_is_the_default_and_opens_as_version_7() {
    let aliases =
        folder_of_aliases().filter(|folder| folder.join("pwsh.exe").symlink_metadata().is_ok());
    let Some(aliases) = aliases else {
        return;
    };
    let windows = std::env::var("SystemRoot").unwrap();
    let path = format!(
        r"{windows}\System32\WindowsPowerShell\v1.0;{}",
        aliases.display()
    );
    let variables = [("PATH", path.as_str()), ("PATHEXT", ".EXE")];
    let variables = variables.map(|(name, value)| (name.to_owned(), value.to_owned()));
    let environment = Environment::from_iter(variables);
    let read_environment = Arc::new(move || environment.clone());
    let resolver = ShellResolver::new(
        look_up_on_path(
            Arc::new(SystemFiles),
            read_environment.clone(),
            Platform::Windows,
        ),
        Arc::new(OffMain::new(
            Arc::new(SystemProcesses),
            Platform::Windows,
            None,
        )),
        read_environment,
        Platform::Windows,
    );
    let shell = resolver.default_shell().await;
    LocalSet::new()
        .run_until(async {
            let line = "'version-' + $PSVersionTable.PSVersion.Major + '.'";
            let args = ["-NoLogo", "-NoProfile", "-Command", line].map(str::to_owned);
            let started = SystemTerminals.start(TerminalStart {
                file: &shell,
                args: &RawArguments::List(args.to_vec()),
                cwd: std::env::temp_dir().to_str().unwrap(),
                env: &process_environment(),
                columns: 100,
                rows: 30,
                name: "xterm-256color",
            });
            let started = started.map_err(|failure| format!("{shell}: {failure:?}"));
            let StartedTerminal { terminal, mut feed } = started.unwrap();
            let mut printed = String::new();
            let reading = async {
                while !(printed.contains("version-5.") || printed.contains("version-7.")) {
                    let chunk = feed.output.recv().await.unwrap();
                    printed.push_str(&String::from_utf8_lossy(&chunk));
                }
            };
            let read = timeout(LIMIT, reading).await;
            assert!(read.is_ok(), "{shell} said in {LIMIT:?} only {printed}");
            assert!(printed.contains("version-7."), "{shell} said {printed}");
            timeout(LIMIT, &mut feed.exited).await.unwrap().unwrap();
            terminal.release();
        })
        .await;
}
