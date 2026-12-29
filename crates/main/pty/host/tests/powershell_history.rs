//! What a real PowerShell keeps of the lines typed into it. Its history is a file of the test, never the user's, and no
//! profile is read.
#![cfg(windows)]

use std::path::Path;
use std::time::Duration;

use kangentic_agent_common::shared::child_env::process_environment;
use kangentic_pty_host::core::terminal::{
    StartedTerminal, TerminalFeed, TerminalStart, TerminalStarter,
};
use kangentic_pty_host::protocol::RawArguments;
use kangentic_pty_host::system_terminals::SystemTerminals;
use kangentic_pty_lifecycle::spawn::pty_spawn::resolve_agent_shell_args;
use tokio::task::LocalSet;
use tokio::time::timeout;

/// Far more than a shell needs, which is 3 seconds at the most for the first one of a computer. Once on Windows that one
/// gave no prompt for 30 seconds.
const LIMIT: Duration = Duration::from_secs(150);
const UP: &str = "\u{1b}[A";

async fn read_until(feed: &mut TerminalFeed, text: &str) {
    let mut printed = String::new();
    let reading = async {
        while !printed.contains(text) {
            let chunk = feed.output.recv().await.unwrap();
            printed.push_str(&String::from_utf8_lossy(&chunk));
        }
    };
    let read = timeout(LIMIT, reading).await;
    assert!(
        read.is_ok(),
        "{text} did not come in {LIMIT:?}, after {printed}"
    );
}

/// Types an agent's line, one of a person, and both again with the arrow keys. `own_handler` is set as a profile would.
/// Answers what the history file then holds, or `None` where this PowerShell is not installed.
async fn kept_by(program: &str, own_handler: &str, folder: &Path) -> Option<Vec<String>> {
    let history = folder.join(format!("{program}-{}.txt", own_handler.len()));
    let mut invocation = resolve_agent_shell_args(program);
    let setup = invocation.args.pop().unwrap();
    let history_option = format!(
        "Set-PSReadLineOption -HistorySavePath '{}'",
        history.display()
    );
    invocation
        .args
        .push(format!("{history_option}; {own_handler}; {setup}"));
    invocation.args.insert(1, "-NoProfile".to_owned());
    let started = SystemTerminals.start(TerminalStart {
        file: &invocation.exe,
        args: &RawArguments::List(invocation.args),
        cwd: folder.to_str().unwrap(),
        env: &process_environment(),
        columns: 200,
        rows: 30,
        name: "xterm-256color",
    });
    let StartedTerminal { terminal, mut feed } = started.ok()?;
    let type_line = |line: &str| terminal.write(&format!("{line}\r")).unwrap();
    // Each prints a word that its own line does not hold.
    type_line("Clear-Host; & cmd /c echo of-the-^agent");
    read_until(&mut feed, "of-the-agent").await;
    type_line("Write-Output ('of-a-' + 'person')");
    read_until(&mut feed, "of-a-person").await;
    type_line(&format!("{UP}{UP}"));
    read_until(&mut feed, "of-the-agent").await;
    // An agent's line can also be in a file that the shell reads.
    std::fs::write(
        folder.join("launch.ps1"),
        "Write-Output ('of-the-' + 'file')",
    )
    .unwrap();
    type_line("Clear-Host; . './launch.ps1'");
    read_until(&mut feed, "of-the-file").await;
    type_line("exit");
    timeout(LIMIT, &mut feed.exited).await.unwrap().unwrap();
    terminal.release();
    let kept = std::fs::read_to_string(history).unwrap();
    Some(kept.lines().map(str::to_owned).collect())
}

/// Better than the original, which leaves some 800 letters in the user's history for each agent.
// runs-here: each shell runs lines that print a word, and ends by itself.
#[tokio::test]
async fn an_agents_line_stays_out_of_the_history_file_and_on_the_arrow_keys() {
    let folder = tempfile::tempdir().unwrap();
    LocalSet::new()
        .run_until(async {
            for program in ["powershell.exe", "pwsh.exe"] {
                let person = "Write-Output ('of-a-' + 'person')";
                let kept = kept_by(program, "", folder.path()).await;
                assert!(
                    kept.is_some() || program == "pwsh.exe",
                    "{program} did not start"
                );
                if let Some(kept) = kept {
                    assert_eq!(kept, [person, "exit"], "{program}");
                }
                // A person's own rule still decides about their lines.
                let own =
                    "Set-PSReadLineOption -AddToHistoryHandler { param($line) $line -ne 'exit' }";
                if let Some(kept) = kept_by(program, own, folder.path()).await {
                    assert_eq!(kept, [person], "{program} with a rule of the user");
                }
            }
        })
        .await;
}
