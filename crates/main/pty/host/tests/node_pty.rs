//! What node-pty did on Linux, done with our terminals: which program starts, what it finds around it, what it prints
//! and how it ends. `fixtures/record-node-pty.mjs` made the recording in the image of the container this runs in.

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::time::Duration;

use kangentic_agent_common::shared::child_env::Environment;
use kangentic_pty_host::core::terminal::{StartedTerminal, TerminalStart, TerminalStarter};
use kangentic_pty_host::protocol::RawArguments;
use kangentic_pty_host::system_terminals::SystemTerminals;
use serde::Deserialize;
use tokio::task::LocalSet;
use tokio::time::timeout;

const LIMIT: Duration = Duration::from_secs(50);
const RECORDING: &str = include_str!("../fixtures/node-pty-linux.json");

#[derive(Deserialize)]
struct Recording {
    root: String,
    files: Vec<File>,
    cases: Vec<Case>,
}

#[derive(Deserialize)]
#[serde(default)]
#[derive(Default)]
struct File {
    path: String,
    folder: bool,
    link: Option<String>,
    text: String,
    mode: u32,
}

#[derive(Deserialize)]
struct Case {
    what: String,
    file: String,
    args: Vec<String>,
    env: Environment,
    cwd: String,
    columns: u32,
    rows: u32,
    term: String,
    input: String,
    /// What is printed before the input is typed. Without it that happens at once.
    #[serde(default)]
    after: String,
    #[serde(flatten)]
    end: End,
}

#[derive(Debug, PartialEq, Deserialize)]
struct End {
    output: String,
    code: i64,
    signal: Option<i64>,
}

fn lay_out(root: &Path, files: &[File]) {
    fs::remove_dir_all(root).ok();
    fs::create_dir(root).unwrap();
    for file in files {
        let place = root.join(&file.path);
        if file.folder {
            fs::create_dir_all(place).unwrap();
        } else if let Some(link) = &file.link {
            symlink(link, place).unwrap();
        } else {
            fs::write(&place, &file.text).unwrap();
            fs::set_permissions(&place, fs::Permissions::from_mode(file.mode)).unwrap();
        }
    }
}

async fn play(case: &Case) -> End {
    let args = RawArguments::List(case.args.clone());
    let started = SystemTerminals.start(TerminalStart {
        file: &case.file,
        args: &args,
        cwd: &case.cwd,
        env: &case.env,
        columns: case.columns,
        rows: case.rows,
        name: &case.term,
    });
    let StartedTerminal { terminal, mut feed } = started.unwrap();
    let ending = async {
        let mut printed = Vec::new();
        let mut typed = case.input.is_empty();
        loop {
            if !typed && String::from_utf8_lossy(&printed).contains(&case.after) {
                terminal.write(&case.input).unwrap();
                typed = true;
            }
            let Some(chunk) = feed.output.recv().await else {
                break;
            };
            printed.extend(chunk);
        }
        let exit = (&mut feed.exited).await.unwrap();
        End {
            output: String::from_utf8(printed).unwrap(),
            code: exit.code,
            signal: exit.signal,
        }
    };
    let end = timeout(LIMIT, ending).await;
    assert!(end.is_ok(), "no end within the limit: {}", case.what);
    end.unwrap()
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn every_start_does_what_node_pty_does() {
    let recording: Recording = serde_json::from_str(RECORDING).unwrap();
    assert!(recording.cases.len() > 200);
    let root = Path::new(&recording.root);
    lay_out(root, &recording.files);
    let tasks = LocalSet::new();
    let differences = tasks.run_until(async {
        let mut differences = Vec::new();
        for case in &recording.cases {
            let end = play(case).await;
            if end != case.end {
                differences.push(format!(
                    "{}\n  {end:?}\n  node-pty: {:?}",
                    case.what, case.end
                ));
            }
        }
        differences
    });
    let differences = differences.await;
    fs::remove_dir_all(root).unwrap();
    let count = differences.len();
    assert!(
        differences.is_empty(),
        "{count}:\n{}",
        differences.join("\n")
    );
}
