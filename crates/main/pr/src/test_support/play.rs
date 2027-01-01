//! Plays a recording that `fixtures/outside.ts` made: the same script answers, and every question is noted.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use std::{fs, io};

use async_trait::async_trait;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use futures_util::future::{BoxFuture, join_all};
use jiff::tz::TimeZone;
use kangentic_agent_common::clock::Clock;
use kangentic_boards_shared::error::{BoardError, CommandCode, CommandFailure, NetworkFailure};
use kangentic_boards_shared::outside::{
    self, CommandOutput, CommandRequest, Commands, DecryptedText, Http, HttpMethod, HttpRequest,
    HttpResponse, SecretFiles, SecretStore,
};
use kangentic_boards_shared::services::site_accounts::{SiteAccount, SiteAccounts};
use kangentic_boards_shared::shared::reports::{HandledReport, ReportLevel, Reporter};
use kangentic_boards_shared::shared::secrets::SecretVault;
use kangentic_boards_shared::shared::service_parts::ServiceParts;
use kangentic_boards_shared::shared::unclassified_defect::{DefectReports, PrLookupCaller};
use kangentic_git_core::Git;
use kangentic_port_fixtures::load;
use kangentic_shared_types::{Number, PRCheck, PRCheckStatus};
use serde::Deserialize;
use serde_json::{Value, json};
use tempfile::TempDir;

use super::{Answer, ScriptedGit};
use crate::shared::connector::{PrConnector, PrCreateInput, PrResolveOptions, ResolvedPr};
use crate::shared::errors::PrError;
use crate::shared::remotes::{GitRemote, Remotes};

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
    Status {
        status: u16,
        body: Option<String>,
        headers: Option<HashMap<String, String>>,
    },
    Offline {
        offline: String,
    },
}

type Saver = Box<dyn Fn(Value) -> BoxFuture<'static, ()> + Send + Sync>;

/// `Outside`
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Outside {
    remotes: Option<Vec<String>>,
    on_host: Option<bool>,
    missing: Option<bool>,
    #[serde(default)]
    sign_ins: Vec<Value>,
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
    sign_ins: Vec<Value>,
    /// The encrypted files of the sign-ins.
    files: Mutex<HashMap<PathBuf, String>>,
    /// Saves a sign-in, for a service that has some.
    save: OnceLock<Saver>,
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
            sign_ins: outside.sign_ins,
            files: Mutex::default(),
            save: OnceLock::new(),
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
    pub fn repository(&self) -> &str {
        self.folder.path().to_str().unwrap()
    }

    /// The sign-ins of a service, read from its file the way the app does when it starts.
    pub async fn signed_in<Account: SiteAccount>(
        self: &Arc<Self>,
        file_name: &str,
        accounts_of: fn(&ServiceParts) -> SiteAccounts<Account>,
    ) -> SiteAccounts<Account> {
        let sites = self.sign_ins.iter().map(|sign_in| {
            let site = sign_in["site"].as_str().unwrap().to_owned();
            (site, sign_in.clone())
        });
        let sites = json!({ "sites": sites.collect::<serde_json::Map<_, _>>() });
        let stored = json!({ "encrypted": format!("p{}", STANDARD.encode(sites.to_string())) });
        let folder = PathBuf::from("/config");
        self.files
            .lock()
            .unwrap()
            .insert(folder.join(file_name), stored.to_string());
        let accounts = accounts_of(&ServiceParts {
            http: self.clone(),
            clock: self.clone(),
            vault: Arc::new(SecretVault::new(self.clone())),
            files: self.clone(),
            config_folder: folder,
        });
        accounts.warm().await;
        let saving = accounts.clone();
        let save: Saver = Box::new(move |sign_in| {
            let accounts = saving.clone();
            Box::pin(async move {
                accounts
                    .save(Account::from_stored(&sign_in).unwrap())
                    .await
                    .unwrap()
            })
        });
        // Only a connector's own recording saves one, and it has one service.
        self.save.get_or_init(|| save);
        accounts
    }

    fn note(&self, line: String) {
        self.asked.lock().unwrap().push(line);
    }

    /// The next answer to a command or a request. `None` when the script has none.
    fn next_answer(&self, line: &str) -> Option<Scripted> {
        self.note(line.to_owned());
        let mut answers = self.answers.lock().unwrap();
        let (_, left) = answers
            .iter_mut()
            .find(|(part, _)| line.contains(part.as_str()))?;
        Some(if left.len() > 1 {
            left.remove(0)
        } else {
            left[0].clone()
        })
    }

    fn answer(&self, line: &str) -> Answer {
        let line = line.replace(self.repository(), "/repo");
        match self.next_answer(&line) {
            Some(Scripted::Printed(stdout)) => Answer::printed(&stdout),
            Some(Scripted::Failed {
                stderr,
                unreachable: Some(true),
                ..
            }) => Answer::Unreachable(stderr),
            Some(Scripted::Failed {
                stderr, exit_code, ..
            }) => Answer::failed(exit_code.unwrap_or(1), &stderr),
            None => Answer::failed(1, &format!("nothing answers {line}")),
            Some(_) => panic!("{line} does not go over the network"),
        }
    }
}
impl Remotes for World {
    fn read_remotes<'call>(
        &'call self,
        _repo_cwd: &'call str,
    ) -> BoxFuture<'call, Option<Arc<[GitRemote]>>> {
        Box::pin(async { Some(super::remotes_of(self.remotes.as_ref()?)) })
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
        let named = request
            .environment
            .iter()
            .find(|(name, _)| name == "GH_REPO");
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
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, NetworkFailure> {
        let method = match request.method {
            HttpMethod::Get => "GET",
            HttpMethod::Post => "POST",
            HttpMethod::Delete => "DELETE",
        };
        let is_sign_in = |(name, _): &&(String, String)| name.eq_ignore_ascii_case("authorization");
        let sign_in = request.headers.iter().find(is_sign_in);
        let sign_in = sign_in.map_or("nobody", |(_, value)| value.as_str());
        let body = request.body.map(|body| format!(" {body}"));
        let line = format!(
            "{method} {} as {sign_in}{}",
            request.url,
            body.unwrap_or_default()
        );
        let answer = self.next_answer(&line);
        // The others who ask at the same time get their turn, as over a real network.
        tokio::time::sleep(Duration::from_millis(1)).await;
        match answer {
            Some(Scripted::Printed(body)) => Ok(HttpResponse::whole(200, Vec::new(), body)),
            Some(Scripted::Status {
                status,
                body,
                headers,
            }) => {
                let headers = headers.unwrap_or_default().into_iter().collect();
                let body = body.unwrap_or_else(|| "{}".to_owned());
                Ok(HttpResponse::whole(status, headers, body))
            }
            Some(Scripted::Offline { offline }) if offline == "timeout" => {
                Err(NetworkFailure::TimedOut)
            }
            Some(Scripted::Offline { offline }) => Err(NetworkFailure::Failed {
                code: Some(offline),
            }),
            Some(Scripted::Failed { .. }) => panic!("{line} is not a command"),
            None => Ok(HttpResponse::whole(404, Vec::new(), "{}")),
        }
    }
}

/// A computer that cannot encrypt, where the app keeps a sign-in as it is.
#[async_trait]
impl SecretStore for World {
    fn is_ready(&self) -> bool {
        true
    }

    async fn is_available(&self) -> bool {
        false
    }

    async fn encrypt(&self, _text: &str) -> Result<Vec<u8>, BoardError> {
        panic!("nothing is encrypted here")
    }

    async fn decrypt(&self, _bytes: &[u8]) -> Result<DecryptedText, BoardError> {
        panic!("nothing is encrypted here")
    }
}

impl SecretFiles for World {
    fn exists(&self, path: &Path) -> bool {
        self.files.lock().unwrap().contains_key(path)
    }

    fn read(&self, path: &Path) -> io::Result<String> {
        let text = self.files.lock().unwrap().get(path).cloned();
        text.ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    fn write_json(&self, path: &Path, value: &Value, _source: &str) -> bool {
        let mut files = self.files.lock().unwrap();
        files.insert(path.to_owned(), value.to_string());
        true
    }

    fn copy(&self, from: &Path, to: &Path) -> io::Result<()> {
        let text = SecretFiles::read(self, from)?;
        self.files.lock().unwrap().insert(to.to_owned(), text);
        Ok(())
    }

    fn remove(&self, path: &Path) -> io::Result<()> {
        self.files.lock().unwrap().remove(path);
        Ok(())
    }
}

impl Reporter for World {
    fn report(&self, _error: &BoardError, report: HandledReport) {
        let level = match report.level {
            ReportLevel::Error => "error",
            ReportLevel::Warning => "warning",
        };
        let tag = |tags: &[(&str, String)], wanted: &str| {
            let found = tags.iter().find(|(name, _)| *name == wanted);
            found.map(|(_, value)| value.clone())
        };
        let [provider, stage, requested_by] = ["provider", "stage", "requested_by"]
            .map(|name| tag(&report.tags, name).unwrap_or_default());
        let caller = tag(&report.detail_tags, "caller").unwrap_or_else(|| "nobody".to_owned());
        self.note(format!(
            "report {level} {provider} {stage} {requested_by} {caller}"
        ));
    }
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
    pub given: Vec<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Options {
    lookup_caller: Option<String>,
    bypass_counts_as_ready: Option<bool>,
}

impl Step {
    pub fn given<T: for<'text> Deserialize<'text>>(&self, index: usize) -> T {
        let value = self.given.get(index).cloned().unwrap_or_default();
        serde_json::from_value(value).unwrap()
    }

    fn options(&self, index: usize) -> PrResolveOptions {
        let options = self.given::<Option<Options>>(index);
        options.map_or_else(PrResolveOptions::default, |options| {
            let callers = [
                PrLookupCaller::RefreshPoll,
                PrLookupCaller::LinkPass,
                PrLookupCaller::Person,
                PrLookupCaller::Agent,
            ];
            let caller_of = |name: String| {
                callers
                    .into_iter()
                    .find(|caller| caller.as_str() == name)
                    .unwrap()
            };
            PrResolveOptions {
                lookup_caller: options.lookup_caller.map(caller_of),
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
                let asking =
                    connector.resolve_for_branch(here, &branch, base.as_deref(), self.options(2));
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
                let asking =
                    connector.resolve_by_commit(here, &sha, hint.as_deref(), self.options(2));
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
                    id: text(0).unwrap(),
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
            "blocked" => {
                let asking = connector.create_blocked_reason(here).unwrap();
                asking.await.map(|block| json!(block))
            }
            "sign-in missing" => {
                let url = text(0).unwrap();
                let asking = connector.sign_in_missing_for(&url).unwrap();
                asking.await.map(|provider| json!(provider))
            }
            "save" => {
                world.save.get().unwrap()(self.given(0)).await;
                Ok(Value::Null)
            }
            "together" => {
                let steps = self.given.iter().map(|step| Self::of(step.clone()));
                let outcomes =
                    steps.map(|step| async move { step.outcome(connector, world).await });
                Ok(Box::pin(join_all(outcomes)).await.into())
            }
            "text" => {
                let text = text(0).unwrap();
                let remotes = [text.clone()];
                let extracted = connector.extract(&text);
                let extracted =
                    extracted.map(|found| json!({ "url": found.url, "number": found.number }));
                let heads = (1..self.given.len()).map(|index| {
                    connector.head_repository_url(&text, &self.given::<String>(index))
                });
                Ok(json!({
                    "remote": connector.matches_remote(&remotes),
                    "command": connector.matches_command(&text),
                    "extract": extracted,
                    "commit": connector.commit_web_url(&remotes, "abc"),
                    "pullRequest": connector.pull_request_repository(&text).unwrap(),
                    "repository": connector.remote_repository(&text).unwrap(),
                    "heads": heads.collect::<Vec<_>>(),
                }))
            }
            other => panic!("{other}"),
        }
    }

    pub fn of(step: Value) -> Self {
        let mut given: Vec<Value> = serde_json::from_value(step).unwrap();
        let method = given.remove(0).as_str().unwrap().to_owned();
        Self { method, given }
    }

    async fn outcome(&self, connector: &dyn PrConnector, world: &World) -> Value {
        outcome_of(self.run(connector, world).await, failure_of)
    }
}

/// `outcomeOf`
pub(crate) fn outcome_of<Failure>(
    answer: Result<Value, Failure>,
    told: impl Fn(&Failure) -> Value,
) -> Value {
    match answer {
        Ok(answer) => json!({ "answer": answer }),
        Err(error) => json!({ "failure": told(&error) }),
    }
}

/// Plays every case of a recording of one connector.
pub(crate) async fn replay<Connector: PrConnector>(
    recording: &str,
    build: impl AsyncFn(Arc<World>, Git) -> Connector,
) {
    replay_with(
        recording,
        build,
        async |connector: &Connector, step: &Step, world: &World| {
            step.outcome(connector, world).await
        },
    )
    .await;
}

/// An empty answer has a text of its own since 62d359c82, which `newer/azure-empty-answers` holds.
const EMPTY_ANSWER: (&str, usize) = ("azure-pull-request", 16);

/// Plays every case of a recording. Each gets a world and a subject of its own, runs its steps one after the
/// other, and has to ask and answer all that the original did.
pub(crate) async fn replay_with<Subject>(
    recording: &str,
    build: impl AsyncFn(Arc<World>, Git) -> Subject,
    run: impl AsyncFn(&Subject, &Step, &World) -> Value,
) {
    // A client that waits before it asks again does not wait here.
    tokio::time::pause();
    let cases = load(env!("CARGO_MANIFEST_DIR"), recording);
    for (index, case) in cases.iter().enumerate() {
        if EMPTY_ANSWER == (recording, index) {
            continue;
        }
        let outside: Outside = case.argument(0);
        let world = Arc::new(World::new(outside));
        let script = Arc::clone(&world);
        let script = move |line: &str| script.answer(line);
        let git = if world.on_host {
            ScriptedGit::remote(script)
        } else {
            ScriptedGit::local(script)
        };
        let subject = build(Arc::clone(&world), git.git.clone()).await;
        let mut told = Vec::new();
        for step in case.argument::<Vec<Value>>(1) {
            let step = Step::of(step);
            if step.method == "wait" {
                world.now.fetch_add(step.given(0), Ordering::SeqCst);
                continue;
            }
            let outcome = run(&subject, &step, &world).await;
            // Work that nobody waits for ends before the next step.
            tokio::time::sleep(Duration::from_secs(600)).await;
            let asked = std::mem::take(&mut *world.asked.lock().unwrap());
            let mut told_here = json!({ "asked": asked });
            let (name, value) = outcome.as_object().unwrap().iter().next().unwrap();
            told_here[name] = value.clone();
            told.push(told_here);
        }
        case.assert_returns(&told);
    }
}
/// The class and the text of a failure.
pub(crate) fn failure_of(error: &PrError) -> Value {
    let output = match error {
        PrError::CreateRefused { output } => Some(output),
        _ => None,
    };
    json!({ "name": error.name(), "message": error.to_string(), "output": output })
}

/// A pull request as the original writes it, without the fields that are `undefined`.
fn resolved_json(found: Option<ResolvedPr>) -> Value {
    let Some(found) = found else {
        return Value::Null;
    };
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
