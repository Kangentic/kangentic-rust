//! Plays a recording that `fixtures/outside.ts` made: the same script answers, and every question is noted.

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use futures_util::future::BoxFuture;
use jiff::tz::TimeZone;
use kangentic_agent_common::clock::Clock;
use kangentic_boards_github_linear::error::{BoardError, CommandCode, CommandFailure, NetworkFailure};
use kangentic_boards_github_linear::outside::{
    self, CommandOutput, CommandRequest, Commands, Http, HttpRequest, HttpResponse,
};
use kangentic_boards_github_linear::shared::reports::{HandledReport, Reporter};
use kangentic_boards_github_linear::shared::unclassified_defect::DefectReports;
use kangentic_git_core::Git;
use kangentic_port_fixtures::load;
use kangentic_shared_types::{Number, PRCheck, PRCheckStatus};
use serde::Deserialize;
use serde_json::{Value, json};
use tempfile::TempDir;

use super::{Answer, ScriptedGit};
use crate::shared::connector::{PrConnector, PrCreateInput, PrResolveOptions, ResolvedPr};
use crate::shared::errors::PrError;
use crate::shared::remotes::Remotes;

const START: i64 = 1_767_225_600_000;

#[derive(Clone, Deserialize)]
#[serde(untagged)]
enum Scripted {
    Printed(String),
    Failed {
        stderr: String,
        #[serde(rename = "exitCode")]
        exit_code: Option<i64>,
        unreachable: Option<bool>,
    },
}

/// `Outside`
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Outside {
    remotes: Option<Vec<String>>,
    on_host: Option<bool>,
    missing: Option<bool>,
    answers: Vec<Vec<Value>>,
}

/// Everything outside the app, for one case.
pub(crate) struct World {
    /// The repository's folder, because git is asked nothing in one that is not there. It reads as `/repo`.
    folder: TempDir,
    temp: TempDir,
    remotes: Option<Vec<String>>,
    on_host: bool,
    /// Neither gh nor az is installed.
    missing: bool,
    answers: Mutex<Vec<(String, Vec<Scripted>)>>,
    asked: Mutex<Vec<String>>,
    now: AtomicI64,
}

impl World {
    fn new(outside: Outside) -> Self {
        let answers = outside.answers.into_iter().map(|mut answers| {
            let part = answers.remove(0).as_str().unwrap().to_owned();
            let left = answers
                .into_iter()
                .map(|answer| serde_json::from_value(answer).unwrap());
            (part, left.collect())
        });
        Self {
            folder: tempfile::tempdir().unwrap(),
            temp: tempfile::tempdir().unwrap(),
            remotes: outside.remotes,
            on_host: outside.on_host == Some(true),
            missing: outside.missing == Some(true),
            answers: Mutex::new(answers.collect()),
            asked: Mutex::default(),
            now: AtomicI64::new(START),
        }
    }

    /// `os.tmpdir()`
    pub fn temp_directory(&self) -> String {
        self.temp.path().to_str().unwrap().to_owned()
    }

    /// The path of the repository.
    fn repository(&self) -> &str {
        self.folder.path().to_str().unwrap()
    }

    fn answer(&self, line: &str) -> Answer {
        let line = line.replace(self.repository(), "/repo");
        let mut answers = self.answers.lock().unwrap();
        let found = answers.iter_mut().find(|(part, _)| line.contains(part.as_str()));
        let answer = match found {
            Some((_, left)) if left.len() > 1 => left.remove(0),
            Some((_, left)) => left[0].clone(),
            None => Scripted::Failed {
                stderr: format!("nothing answers {line}"),
                exit_code: None,
                unreachable: None,
            },
        };
        self.asked.lock().unwrap().push(line);
        match answer {
            Scripted::Printed(stdout) => Answer::printed(&stdout),
            Scripted::Failed {
                stderr,
                unreachable: Some(true),
                ..
            } => Answer::Unreachable(stderr),
            Scripted::Failed {
                stderr, exit_code, ..
            } => Answer::failed(exit_code.unwrap_or(1), &stderr),
        }
    }
}

impl Remotes for World {
    fn read_remote_urls<'call>(&'call self, _repo_cwd: &'call str) -> BoxFuture<'call, Option<Vec<String>>> {
        Box::pin(async { self.remotes.clone() })
    }
}

impl Clock for World {
    fn now_ms(&self) -> i64 {
        self.now.load(Ordering::SeqCst)
    }
}

impl outside::Clock for World {
    fn now_ms(&self) -> i64 {
        self.now.load(Ordering::SeqCst)
    }

    fn zone(&self) -> TimeZone {
        TimeZone::UTC
    }
}

#[async_trait]
impl Commands for World {
    async fn find(&self, name: &str) -> Option<String> {
        (!self.missing).then(|| name.to_owned())
    }

    fn environment(&self) -> Vec<(String, String)> {
        Vec::new()
    }

    async fn run(&self, request: CommandRequest) -> Result<CommandOutput, BoardError> {
        let mut arguments = request.arguments;
        // How Windows starts az. The recordings are from Linux, and the client's own crate proves both.
        if request.program == "cmd.exe" {
            arguments.drain(..2);
        }
        let program = if request.program == "cmd.exe" {
            "az"
        } else {
            &request.program
        };
        let mut folder = request.folder;
        for argument in &mut arguments {
            if let Some(file) = argument.strip_prefix("--body-file=") {
                *argument = format!("--body-file=<{}>", fs::read_to_string(file).unwrap());
            } else if argument == "@text.txt" {
                // az is started in the folder of the file, and told its bare name.
                let file = Path::new(&folder.unwrap()).join("text.txt");
                *argument = format!("@<{}>", fs::read_to_string(file).unwrap());
                folder = Some("<temp>".to_owned());
            }
        }
        let folder = folder.map(|folder| format!("{folder}> "));
        let named = request.environment.iter().find(|(name, _)| name == "GH_REPO");
        let named = named.map(|(_, repository)| format!("GH_REPO={repository} "));
        let line = format!(
            "{}{}{} {}",
            folder.unwrap_or_default(),
            named.unwrap_or_default(),
            program,
            arguments.join(" ")
        );
        match self.answer(&line) {
            Answer::Ends {
                code: 0,
                stdout,
                stderr,
            } => Ok(CommandOutput { stdout, stderr }),
            Answer::Ends { code, stderr, .. } => Err(BoardError::Command(CommandFailure {
                message: format!("Command failed\n{stderr}"),
                stderr: Some(stderr),
                code: Some(CommandCode::Exit(code)),
                killed: false,
            })),
            other => panic!("a program cannot answer {other:?}"),
        }
    }
}

#[async_trait]
impl Http for World {
    async fn send(&self, _request: HttpRequest) -> Result<HttpResponse, NetworkFailure> {
        panic!("no recording asks the network yet")
    }
}

impl Reporter for World {
    fn report(&self, _error: &BoardError, _report: HandledReport) {}
}

impl DefectReports for World {
    fn ran_for_bucket(&self, _milliseconds: f64) -> String {
        String::new()
    }

    fn output_shape(&self, _output: &str) -> String {
        String::new()
    }

    fn output_length_bucket(&self, _output: &str) -> String {
        String::new()
    }
}

/// One step: what is called, and its arguments.
struct Step {
    method: String,
    given: Vec<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Options {
    lookup_caller: Option<String>,
    bypass_counts_as_ready: Option<bool>,
}

impl Step {
    fn given<T: for<'text> Deserialize<'text>>(&self, index: usize) -> T {
        let value = self.given.get(index).cloned().unwrap_or_default();
        serde_json::from_value(value).unwrap()
    }

    fn options(&self, index: usize) -> PrResolveOptions {
        let options = self.given::<Option<Options>>(index);
        options.map_or_else(PrResolveOptions::default, |options| {
            // It only names the asker in a report, and what is asked does not change.
            assert!(matches!(
                options.lookup_caller.as_deref(),
                None | Some("refresh_poll")
            ));
            PrResolveOptions {
                lookup_caller: None,
                bypass_counts_as_ready: options.bypass_counts_as_ready,
            }
        })
    }

    /// `step` of `driver` in `outside.ts`.
    async fn run(&self, connector: &dyn PrConnector, world: &World) -> Result<Value, PrError> {
        let here = world.repository();
        let text = |index| self.given::<Option<String>>(index);
        match self.method.as_str() {
            "branch" => {
                let (branch, base) = (text(0).unwrap(), text(1));
                let asking = connector.resolve_for_branch(here, &branch, base.as_deref(), self.options(2));
                asking.unwrap().await.map(resolved_json)
            }
            "number" => {
                let asking = connector.resolve_by_number(here, self.given(0), self.options(1));
                asking.unwrap().await.map(resolved_json)
            }
            "readiness" => {
                let asking = connector.resolve_by_number(here, self.given(0), self.options(1));
                let found = asking.unwrap().await?;
                Ok(json!(found.and_then(|found| found.merge_readiness)))
            }
            "commit" => {
                let (sha, hint) = (text(0).unwrap(), text(1));
                let asking = connector.resolve_by_commit(here, &sha, hint.as_deref(), self.options(2));
                asking.unwrap().await.map(resolved_json)
            }
            "url" => {
                let url = text(0).unwrap();
                let asking = connector.resolve_by_url(&url, here, self.options(1));
                asking.unwrap().await.map(resolved_json)
            }
            "checks" => {
                let asking = connector.list_checks(here, self.given(0));
                asking.unwrap().await.map(|checks| json!(checks))
            }
            "log" => {
                let check = PRCheck {
                    id: String::new(),
                    name: String::new(),
                    group: None,
                    url: text(0).unwrap(),
                    status: PRCheckStatus::Failed.into(),
                    has_log: true,
                };
                let number = self.given::<Option<Number>>(2).unwrap_or(Number::from(1));
                let asking = connector.fetch_check_log(here, number, &check, self.given(1));
                asking.unwrap().await.map(|log| json!(log))
            }
            "create" => {
                let input = self.given::<Value>(0);
                let field = |name: &str| input[name].as_str().unwrap().to_owned();
                let input = PrCreateInput {
                    head: field("head"),
                    base: field("base"),
                    title: field("title"),
                    body: field("body"),
                    draft: input["draft"].as_bool().unwrap(),
                };
                let created = connector.create_pull_request(here, &input).unwrap().await;
                // The file with the description is gone, whatever came of it.
                assert_eq!(world.temp.path().read_dir().unwrap().count(), 0);
                created.map(|created| json!({ "number": created.number, "url": created.url }))
            }
            other => panic!("{other}"),
        }
    }
}

/// Plays every case of a recording. Each gets a world and a connector of its own, runs its steps one after the
/// other, and has to ask and answer all that the original did.
pub(crate) async fn replay<Connector: PrConnector>(
    recording: &str,
    build: impl Fn(&Arc<World>, Git) -> Connector,
) {
    for case in load(env!("CARGO_MANIFEST_DIR"), recording) {
        let outside: Outside = case.argument(0);
        let world = Arc::new(World::new(outside));
        let script = Arc::clone(&world);
        let script = move |line: &str| script.answer(line);
        let git = if world.on_host {
            ScriptedGit::remote(script)
        } else {
            ScriptedGit::local(script)
        };
        let connector = build(&world, git.git.clone());
        let mut told = Vec::new();
        for mut given in case.argument::<Vec<Vec<Value>>>(1) {
            let method = given.remove(0).as_str().unwrap().to_owned();
            if method == "wait" {
                world.now.fetch_add(given[0].as_i64().unwrap(), Ordering::SeqCst);
                continue;
            }
            let outcome = Step { method, given }.run(&connector, &world).await;
            let asked = std::mem::take(&mut *world.asked.lock().unwrap());
            told.push(match outcome {
                Ok(answer) => json!({ "asked": asked, "answer": answer }),
                Err(error) => json!({ "asked": asked, "failure": failure_of(&error) }),
            });
        }
        case.assert_returns(&told);
    }
}

/// Compares what a connector reads from a text and an address, which asks nobody. `head` is what it makes of
/// the address of a fork.
pub(crate) fn replay_text<Connector: PrConnector>(
    recording: &str,
    build: impl Fn(&Arc<World>, Git) -> Connector,
    head: impl Fn(&Connector, &str) -> Value,
) {
    let world = Arc::new(World::new(Outside::default()));
    let connector = build(&world, ScriptedGit::local(|line| panic!("{line}")).git.clone());
    for case in load(env!("CARGO_MANIFEST_DIR"), recording) {
        let text: String = case.argument(0);
        let remotes = [text.clone()];
        let extracted = connector
            .extract(&text)
            .map(|found| json!({ "url": found.url, "number": found.number }));
        case.assert_returns(&json!({
            "remote": connector.matches_remote(&remotes),
            "command": connector.matches_command(&text),
            "extract": extracted,
            "commit": connector.commit_web_url(&remotes, "abc"),
            "pullRequest": connector.pull_request_repository(&text).unwrap(),
            "repository": connector.remote_repository(&text).unwrap(),
            "head": head(&connector, &text),
        }));
    }
}
/// The class and the text of a failure.
fn failure_of(error: &PrError) -> Value {
    let output = match error {
        PrError::CreateRefused { output } => Some(output),
        _ => None,
    };
    json!({ "name": error.name(), "message": error.to_string(), "output": output })
}

/// A pull request as the original writes it, without the fields that are `undefined`.
fn resolved_json(found: Option<ResolvedPr>) -> Value {
    let Some(found) = found else { return Value::Null };
    let mut written = json!({ "url": found.url, "number": found.number, "state": found.state });
    if let Some(base) = found.base_ref_name {
        written["baseRefName"] = base.into();
    }
    if let Some(updated_at) = found.updated_at {
        written["updatedAt"] = updated_at.into();
    }
    if let Some(readiness) = found.merge_readiness {
        written["mergeReadiness"] = json!(readiness);
    }
    if let Some(head) = found.head {
        written["head"] = json!(head);
    }
    written
}
