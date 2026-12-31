//! Whether agents can reach the app's server, over a server and distros that answer what a scenario says. Nothing
//! is called and no program is started.

use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::wsl_distro::{WslDistros, WslExec};
use kangentic_agent_common::clock::SystemClock;
use kangentic_agent_common::files::Files as _;
use kangentic_agent_common::utility_process::off_main_exec::{ExecError, ExecFailure, ExecOutput};
use kangentic_agent_core::server::McpServerAddress;
use kangentic_agent_core::server::connection_check::{
    ConnectionCheck, ConnectionQuestion, wsl_distros_of_cli_paths,
};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_port_fixtures::load;
use kangentic_pty_lifecycle::readers::wsl_mcp_relay::{RelayAnswer, RelayHttp, RelayPost};
use serde::Deserialize;
use serde_json::{Value, json};

use super::stand_in::held;
use super::transcripts::world::Conversations;

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
struct Run {
    stdout: String,
    stderr: String,
    killed: bool,
    failed: bool,
}

#[derive(Clone, Deserialize)]
#[serde(untagged)]
enum Answers {
    Status(u16),
    Failed {
        message: String,
        cause: Option<String>,
    },
}

#[derive(Clone, Deserialize)]
#[serde(untagged)]
enum Facts {
    Mode(String),
    Unreadable { failure: String },
}

#[derive(Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Scenario {
    answers: Option<Answers>,
    start_failure: Option<String>,
    project_id: Option<String>,
    distros: Vec<String>,
    start_stopped: bool,
    running: Vec<String>,
    facts: Option<Facts>,
    run: Option<Run>,
    inherited_wsl_env: Option<String>,
}

type Asked = Arc<Mutex<Vec<Value>>>;

struct Server {
    answers: Answers,
    asked: Asked,
}

impl RelayHttp for Server {
    fn post(&self, post: RelayPost) -> LocalBoxFuture<'static, Result<RelayAnswer, Caught>> {
        assert_eq!(post.timeout, Duration::from_secs(3));
        held(&self.asked).push(json!(["post", post.url, post.token, post.body]));
        let answer = match self.answers.clone() {
            Answers::Status(status) => Ok(RelayAnswer {
                status,
                content_type: String::new(),
                body: Ok(Vec::new()),
            }),
            Answers::Failed { message, cause } => {
                let facts = Caught::named("TypeError", &message).facts().clone();
                let cause = cause.map(|cause| Caught::named("Error", &cause));
                Err(Caught::new(facts, cause))
            }
        };
        Box::pin(async move { answer })
    }
}

fn exec_failure(run: &Run) -> ExecError {
    ExecError::Failed(Box::new(ExecFailure {
        message: "Command failed: wsl.exe\nand more".to_owned(),
        code: None,
        exit_code: Some(1),
        killed: run.killed,
        signal: None,
        stdout: run.stdout.clone(),
        stderr: run.stderr.clone(),
        cmd: None,
    }))
}

/// The runs that look at a distro, before the one that is checked.
fn distro_reads(scenario: &Scenario, asked: &Asked) -> WslExec {
    let (scenario, asked) = (scenario.clone(), Arc::clone(asked));
    Arc::new(move |args, _| {
        let output = |stdout: String| {
            Ok(ExecOutput {
                stdout,
                stderr: String::new(),
            })
        };
        let answer = if args[0] == "-l" {
            output(scenario.running.join("\r\n"))
        } else if args.len() == 6 {
            held(&asked).push(json!(["facts", args[1]]));
            match &scenario.facts {
                Some(Facts::Unreadable { failure }) => Err(exec_failure(&Run {
                    stderr: failure.clone(),
                    ..Run::default()
                })),
                _ => output(
                    "__KANGENTIC_ENV_BEGIN__\nHOME=/home/dev\nPATH=/bin\n__KANGENTIC_ENV_END__\n"
                        .to_owned(),
                ),
            }
        } else {
            let mode = match &scenario.facts {
                Some(Facts::Mode(mode)) => mode,
                _ => "nat",
            };
            let share = r"\\wsl.localhost\Ubuntu\";
            output(format!("{share}home\\dev\n{share}\n{mode}\n"))
        };
        Box::pin(async move { answer })
    })
}

/// Says when the relay ends.
struct Relay(Asked);

impl Drop for Relay {
    fn drop(&mut self) {
        held(&self.0).push(json!(["close"]));
    }
}

fn check_of(scenario: &Scenario, files: Arc<Conversations>, asked: &Asked) -> ConnectionCheck {
    let answers = scenario.answers.clone().unwrap_or(Answers::Status(200));
    let runs = Arc::clone(asked);
    let initialized = || Run {
        stdout: "{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{}}\n".to_owned(),
        ..Run::default()
    };
    let run = scenario.run.clone().unwrap_or_else(initialized);
    let relays = Arc::clone(asked);
    let disk = Arc::clone(&files);
    ConnectionCheck {
        http: Rc::new(Server {
            answers,
            asked: Arc::clone(asked),
        }),
        distros: Arc::new(WslDistros::new(
            distro_reads(scenario, asked),
            Arc::new(SystemClock),
        )),
        run_wsl: Arc::new(move |args, variables, timeout| {
            held(&runs).push(json!(["wsl", args, variables, timeout.as_millis() as u64]));
            let answer = if run.failed {
                Err(exec_failure(&run))
            } else {
                Ok(ExecOutput {
                    stdout: run.stdout.clone(),
                    stderr: run.stderr.clone(),
                })
            };
            Box::pin(async move { answer })
        }),
        start_relay: Arc::new(move |directory, events| {
            assert_eq!(events, format!("{directory}\\events.jsonl"));
            // The folder is ready before its relay is.
            assert!(disk.exists(&format!("{directory}\\wsl-hooks\\wsl-hook.sh")));
            held(&relays).push(json!(["relay", directory]));
            Box::new(Relay(Arc::clone(&relays)))
        }),
        files,
        temp_directory: r"C:\temp".to_owned(),
        inherited_wslenv: scenario.inherited_wsl_env.clone(),
        platform: Platform::Windows,
    }
}

async fn answer_to(scenario: &Scenario, check: &ConnectionCheck) -> Value {
    let server = McpServerAddress {
        base_url: "http://127.0.0.1:4100/mcp".to_owned(),
        token: "the-token".to_owned(),
    };
    let question = ConnectionQuestion {
        server: scenario.answers.as_ref().map(|_| &server),
        start_failure: scenario.start_failure.as_deref(),
        project_id: scenario.project_id.as_deref(),
        distros: &scenario.distros,
        start_stopped_distros: scenario.start_stopped,
    };
    json!(check.check(question).await)
}

#[tokio::test]
async fn the_check_answers_and_asks_as_the_original_does() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "connection-check") {
        let scenario: Scenario = case.argument(0);
        let files = Arc::new(Conversations::default());
        for (path, text) in case.files() {
            files.write(path, text.as_bytes()).expect("a file");
        }
        let asked = Asked::default();
        let check = check_of(&scenario, files.clone(), &asked);
        let answer = answer_to(&scenario, &check).await;
        case.assert_returns(&json!({ "answer": answer, "asked": *held(&asked) }));
        case.assert_files(&files.texts());
    }
}

#[tokio::test]
async fn a_folder_that_cannot_be_made_is_the_error() {
    let scenario = Scenario {
        answers: Some(Answers::Status(200)),
        distros: vec!["Ubuntu".to_owned()],
        start_stopped: true,
        ..Scenario::default()
    };
    let asked = Asked::default();
    let check = check_of(&scenario, Arc::default(), &asked);
    let error = r"From Ubuntu: ENOENT: no such file or directory, mkdtemp 'C:\temp\kangentic-mcp-check-XXXXXX'";
    let expected = json!({ "connected": false, "error": error });
    assert_eq!(answer_to(&scenario, &check).await, expected);
    // Neither a relay nor a run follows the read of the distro.
    assert_eq!(held(&asked).last(), Some(&json!(["facts", "Ubuntu"])));
}

#[tokio::test]
async fn a_script_that_cannot_be_written_is_the_error_and_nothing_runs() {
    let scenario = Scenario {
        answers: Some(Answers::Status(200)),
        distros: vec!["Ubuntu".to_owned()],
        start_stopped: true,
        ..Scenario::default()
    };
    let files = Arc::new(Conversations::default());
    // A file in the temporary folder, so that the folder of the check can be made.
    files.write(r"C:\temp\kept", b"").expect("a file");
    files.refuses_files.store(true, Ordering::SeqCst);
    let asked = Asked::default();
    let check = check_of(&scenario, files, &asked);
    let error = r"From Ubuntu: EPERM: operation not permitted, open 'C:\temp\kangentic-mcp-check-000001\wsl-hooks\signal'";
    let expected = json!({ "connected": false, "error": error });
    assert_eq!(answer_to(&scenario, &check).await, expected);
    assert_eq!(held(&asked).last(), Some(&json!(["facts", "Ubuntu"])));
}

#[test]
fn the_distros_of_the_cli_paths_are_named_once() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "connection-check-distros") {
        let paths: IndexMap<String, Option<String>> = case.argument(0);
        let paths = paths
            .iter()
            .map(|(agent, path)| (agent.as_str(), path.as_deref()));
        let supports_wsl = |agent: &str| ["claude", "codex", "gemini"].contains(&agent);
        case.assert_returns(&wsl_distros_of_cli_paths(
            paths,
            supports_wsl,
            Platform::Windows,
        ));
    }
}
