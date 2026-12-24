//! Plays a recording that `fixtures/outside.ts` made: the same script answers, and every question is noted.

use std::fs;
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
use kangentic_port_fixtures::Case;
use serde::Deserialize;
use serde_json::{Value, json};
use tempfile::TempDir;

use super::{Answer, ScriptedGit};
use crate::shared::connector::{PrCreated, ResolvedPr};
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
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Outside {
    remotes: Option<Vec<String>>,
    on_host: Option<bool>,
    answers: Vec<Vec<Value>>,
}

/// Everything outside the app, for one case.
pub(crate) struct World {
    /// The repository's folder, because git is asked nothing in one that is not there. It reads as `/repo`.
    folder: TempDir,
    remotes: Option<Vec<String>>,
    answers: Mutex<Vec<(String, Vec<Scripted>)>>,
    asked: Mutex<Vec<String>>,
    now: AtomicI64,
}

impl World {
    /// Nothing is there, and nobody answers.
    pub fn empty() -> Arc<Self> {
        Arc::new(Self::new(None, Vec::new()))
    }

    fn new(remotes: Option<Vec<String>>, answers: Vec<(String, Vec<Scripted>)>) -> Self {
        Self {
            folder: tempfile::tempdir().unwrap(),
            remotes,
            answers: Mutex::new(answers),
            asked: Mutex::default(),
            now: AtomicI64::new(START),
        }
    }

    /// The path of the repository.
    pub fn repository(&self) -> &str {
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
        Some(name.to_owned())
    }

    fn environment(&self) -> Vec<(String, String)> {
        Vec::new()
    }

    async fn run(&self, request: CommandRequest) -> Result<CommandOutput, BoardError> {
        let folder = request.folder.map(|folder| format!("{folder}> "));
        let named = request.environment.iter().find(|(name, _)| name == "GH_REPO");
        let named = named.map(|(_, repository)| format!("GH_REPO={repository} "));
        let arguments: Vec<String> = request.arguments.iter().map(|text| with_contents(text)).collect();
        let line = format!(
            "{}{}{} {}",
            folder.unwrap_or_default(),
            named.unwrap_or_default(),
            request.program,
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

/// The file a description is in has a new name each time, so what it holds stands in its place.
fn with_contents(argument: &str) -> String {
    argument.strip_prefix("--body-file=").map_or_else(
        || argument.to_owned(),
        |file| format!("--body-file=<{}>", fs::read_to_string(file).unwrap()),
    )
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
pub(crate) struct Step {
    pub method: String,
    given: Vec<Value>,
}

impl Step {
    pub fn given<T: for<'text> Deserialize<'text>>(&self, index: usize) -> T {
        let value = self.given.get(index).cloned().unwrap_or_default();
        serde_json::from_value(value).unwrap()
    }
}

/// Sets the case's world up, runs its steps one after the other, and compares all they asked and answered.
pub(crate) async fn play<Rig>(
    case: &Case,
    build: impl FnOnce(&Arc<World>, ScriptedGit) -> Rig,
    run: impl AsyncFn(&Rig, &Step) -> Result<Value, PrError>,
) {
    let outside: Outside = case.argument(0);
    let answers = outside.answers.into_iter().map(|mut answers| {
        let part = answers.remove(0).as_str().unwrap().to_owned();
        let left = answers
            .into_iter()
            .map(|answer| serde_json::from_value(answer).unwrap());
        (part, left.collect())
    });
    let world = Arc::new(World::new(outside.remotes, answers.collect()));
    let script = Arc::clone(&world);
    let script = move |line: &str| script.answer(line);
    let git = if outside.on_host == Some(true) {
        ScriptedGit::remote(script)
    } else {
        ScriptedGit::local(script)
    };
    let rig = build(&world, git);
    let mut told = Vec::new();
    for mut given in case.argument::<Vec<Vec<Value>>>(1) {
        let method = given.remove(0).as_str().unwrap().to_owned();
        if method == "wait" {
            world.now.fetch_add(given[0].as_i64().unwrap(), Ordering::SeqCst);
            continue;
        }
        let outcome = run(&rig, &Step { method, given }).await;
        let asked = std::mem::take(&mut *world.asked.lock().unwrap());
        told.push(match outcome {
            Ok(answer) => json!({ "asked": asked, "answer": answer }),
            Err(error) => json!({ "asked": asked, "failure": failure_of(&error) }),
        });
    }
    case.assert_returns(&told);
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
pub(crate) fn resolved_json(found: Option<ResolvedPr>) -> Value {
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

pub(crate) fn created_json(created: &PrCreated) -> Value {
    json!({ "number": created.number, "url": created.url })
}
