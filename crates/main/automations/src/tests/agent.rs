//! The app's own runs of an agent: finding the Automation agent, naming, condition checks and their record.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::pin::pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use futures_util::future::{LocalBoxFuture, pending};
use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::agent_detector::AgentInfo;
use kangentic_agent_common::shared::abort_utils::AbortError;
use kangentic_db_repositories::RecordBackgroundCallInput;
use kangentic_shared_types::{
    AgentCapabilities, AnswerCapabilities, AppConfig, AppConfigAutomation, BackgroundCallJob,
    Secret,
};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::bench::{Answer, Bench, Values, replay};
use super::cases;
use crate::app::{
    AgentRun, AnswerAgent, AnswerAgents, AnswerFolders, BackgroundAccounts, BackgroundRunAccount,
    CallRecords, Failure, InRunFolder,
};
use crate::conditions::condition_check::unanswered_warning;
use crate::{
    AbortController, AutomationAgent, AutomationAgentJob, BackgroundCalls, ConditionCheckCall,
    ConditionCheckJob, ConditionCheckLimits, ConditionChecks, NamingCall,
};

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct FakeAgent {
    name: String,
    mute: bool,
    nameless: bool,
    capabilities: Option<Value>,
    detect: Option<VecDeque<Option<String>>>,
    discover: Option<VecDeque<Value>>,
    accounts: Option<String>,
}

impl Default for FakeAgent {
    fn default() -> Self {
        Self {
            name: "fake".to_owned(),
            mute: false,
            nameless: false,
            capabilities: None,
            detect: None,
            discover: None,
            accounts: None,
        }
    }
}

#[derive(Clone, Deserialize)]
struct WorldAccount {
    id: String,
    env: IndexMap<String, Secret>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct World {
    agents: Vec<FakeAgent>,
    automation: Option<AppConfigAutomation>,
    cli_paths: IndexMap<String, Option<String>>,
    account: Option<WorldAccount>,
    record_fails: bool,
}

impl Default for World {
    fn default() -> Self {
        Self {
            agents: vec![FakeAgent::default()],
            automation: Some(AppConfigAutomation {
                agent: Some(Some("fake".to_owned())),
                ..AppConfigAutomation::default()
            }),
            cli_paths: IndexMap::new(),
            account: None,
            record_fails: false,
        }
    }
}

/// A run that waits for the test to end it.
struct Held {
    end: Option<oneshot::Sender<Result<String, Failure>>>,
    on_usage: crate::app::OnUsage,
}

/// The app around the calls.
struct FakeApp {
    bench: Rc<Bench>,
    world: World,
}

struct Adapter {
    fake: FakeAgent,
    display_name: String,
    capabilities: Option<AnswerCapabilities>,
    detect: RefCell<VecDeque<Option<String>>>,
    discover: RefCell<VecDeque<Value>>,
    bench: Rc<Bench>,
    held: Rc<RefCell<Vec<Held>>>,
    stop_at_detect: StopAtDetect,
}

/// A list whose last item repeats.
fn next_of<T: Clone>(items: &RefCell<VecDeque<T>>) -> T {
    let mut items = items.borrow_mut();
    if items.len() > 1 {
        items.pop_front().unwrap()
    } else {
        items[0].clone()
    }
}

impl Adapter {
    fn run(
        &self,
        kind: &'static str,
        run: AgentRun,
    ) -> LocalBoxFuture<'_, Result<String, Failure>> {
        let folders = [
            run.cwd == "/tmp/kangentic-ask-home",
            run.run_directory == "/tmp/kangentic-answer-1",
        ];
        self.bench.log(json!([kind, self.held.borrow().len(), {
            "prompt": run.prompt,
            "cliPath": run.cli_path,
            "folders": folders,
            "model": run.model,
            "effort": run.effort,
            "accountEnv": run.account_env,
        }]));
        let (end, ended) = oneshot::channel();
        self.held.borrow_mut().push(Held {
            end: Some(end),
            on_usage: run.on_usage,
        });
        Box::pin(async { ended.await.unwrap() })
    }
}

impl AnswerAgent for Adapter {
    fn name(&self) -> &str {
        &self.fake.name
    }

    fn display_name(&self) -> &str {
        &self.display_name
    }

    fn answer_capabilities(&self) -> Option<&AnswerCapabilities> {
        self.capabilities.as_ref()
    }

    fn can_answer(&self) -> bool {
        !self.fake.mute
    }

    fn can_summarize(&self) -> bool {
        !self.fake.nameless
    }

    fn can_discover_capabilities(&self) -> bool {
        self.fake.discover.is_some()
    }

    fn has_folder_accounts(&self) -> bool {
        self.fake.accounts.as_deref() == Some("folder")
    }

    fn detect<'a>(
        &'a self,
        override_path: Option<&'a str>,
    ) -> LocalBoxFuture<'a, Result<AgentInfo, Failure>> {
        Box::pin(async move {
            self.bench
                .log(json!(["detect", self.fake.name, override_path]));
            if let Some(stop) = self.stop_at_detect.take() {
                stop.abort();
            }
            let path = next_of(&self.detect);
            match path.as_deref() {
                Some("fails") => return Err("spawn EACCES".into()),
                Some("hangs") => pending::<()>().await,
                _ => {}
            }
            Ok(AgentInfo {
                found: path.is_some(),
                path,
                ..AgentInfo::default()
            })
        })
    }

    fn discover_capabilities<'a>(
        &'a self,
        cli_path: &'a str,
    ) -> LocalBoxFuture<'a, Result<Option<AgentCapabilities>, Failure>> {
        Box::pin(async move {
            self.bench
                .log(json!(["discover", self.fake.name, cli_path]));
            let found = next_of(&self.discover);
            if found == "fails" {
                return Err("It does not say.".into());
            }
            Ok(serde_json::from_value(found).unwrap())
        })
    }

    fn answer(&self, run: AgentRun) -> LocalBoxFuture<'_, Result<String, Failure>> {
        self.run("ask", run)
    }

    fn summarize(&self, run: AgentRun) -> LocalBoxFuture<'_, Result<String, Failure>> {
        self.run("name", run)
    }
}

struct AgentList(Vec<Rc<dyn AnswerAgent>>);

impl AnswerAgents for AgentList {
    fn list(&self) -> Vec<Rc<dyn AnswerAgent>> {
        self.0.clone()
    }
}

impl BackgroundAccounts for FakeApp {
    fn for_run<'a>(
        &'a self,
        agent: &'a str,
        cli_path: &'a str,
    ) -> LocalBoxFuture<'a, Option<BackgroundRunAccount>> {
        Box::pin(async move {
            self.bench.log(json!(["account", agent, cli_path]));
            self.world
                .account
                .clone()
                .map(|account| BackgroundRunAccount {
                    id: account.id,
                    env: account.env,
                })
        })
    }

    fn check_plan_after_failed_run(&self, account_id: &str) {
        self.bench
            .log(json!(["check-plan", account_id, "failed-run"]));
    }
}

impl AnswerFolders for FakeApp {
    fn home(&self) -> LocalBoxFuture<'_, Result<String, Failure>> {
        Box::pin(async { Ok("/tmp/kangentic-ask-home".to_owned()) })
    }

    fn with_run_folder(&self, work: InRunFolder) -> LocalBoxFuture<'_, Result<String, Failure>> {
        work("/tmp/kangentic-answer-1".to_owned())
    }
}

impl CallRecords for FakeApp {
    fn record(&self, project_id: &str, call: &RecordBackgroundCallInput) -> Result<(), Failure> {
        self.bench.log(json!(["record", project_id, {
            "id": call.id,
            "job": call.job,
            "taskId": call.task_id,
            "swimlaneId": call.swimlane_id,
            "agent": call.agent,
            "requestedModel": call.requested_model,
            "effort": call.effort,
            "usage": call.usage,
            "durationMs": call.duration_ms,
            "outcome": call.outcome,
            "detail": call.detail,
            "startedAt": call.started_at,
        }]));
        if self.world.record_fails {
            return Err("database is locked".into());
        }
        Ok(())
    }
}

/// Stopped when the agent is next looked for: a task that moves while the check starts.
type StopAtDetect = Rc<RefCell<Option<AbortController>>>;

/// The parts of one list of calls.
pub(super) struct TestApp {
    stop_at_detect: StopAtDetect,
    agent: Rc<AutomationAgent>,
    pub(super) checks: ConditionChecks,
    pub(super) config: Rc<AppConfig>,
    held: Rc<RefCell<Vec<Held>>>,
    signals: RefCell<HashMap<String, AbortController>>,
}

pub(super) fn app(bench: &Rc<Bench>, world: World) -> TestApp {
    let held = Rc::<RefCell<Vec<Held>>>::default();
    let stop_at_detect = StopAtDetect::default();
    let adapters = world.agents.iter().map(|fake| {
        let capabilities = fake.capabilities.as_ref().map(|changes| {
            let mut all =
                json!({ "streaming": false, "search": false, "model": false, "effort": false });
            all.as_object_mut()
                .unwrap()
                .extend(changes.as_object().unwrap().clone());
            serde_json::from_value(all).unwrap()
        });
        let found = || VecDeque::from([Some(format!("/bin/{}", fake.name))]);
        Rc::new(Adapter {
            display_name: fake.name.to_uppercase(),
            capabilities,
            detect: RefCell::new(fake.detect.clone().unwrap_or_else(found)),
            discover: RefCell::new(fake.discover.clone().unwrap_or_default()),
            fake: fake.clone(),
            bench: bench.clone(),
            held: held.clone(),
            stop_at_detect: stop_at_detect.clone(),
        }) as Rc<dyn AnswerAgent>
    });
    let agents = Rc::new(AgentList(adapters.collect()));
    let mut config = AppConfig::default();
    config.automation.clone_from(&world.automation);
    config.agent.cli_paths.clone_from(&world.cli_paths);
    let fake = Rc::new(FakeApp {
        bench: bench.clone(),
        world,
    });
    let calls = BackgroundCalls::new(
        fake.clone(),
        bench.clone(),
        bench.clone(),
        bench.timers.clone(),
    );
    let agent = Rc::new(AutomationAgent::new(agents, fake.clone(), fake, calls));
    TestApp {
        stop_at_detect,
        checks: ConditionChecks::new(agent.clone()),
        agent,
        config: Rc::new(config),
        held,
        signals: RefCell::default(),
    }
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Limits {
    signal: Option<String>,
    timeout_ms: Option<f64>,
}

impl TestApp {
    /// Ends the run that waits.
    pub(super) fn answer(&self, reply: &str) {
        self.end(0, Ok(reply.to_owned()));
    }

    pub(super) fn fail(&self, error: &str) {
        self.end(0, Err(error.into()));
    }

    fn signal(&self, name: &str) -> AbortController {
        let mut signals = self.signals.borrow_mut();
        signals.entry(name.to_owned()).or_default().clone()
    }

    fn call(&self, method: &str, values: &Values<'_>) -> Answer {
        let (agent, checks, config) =
            (self.agent.clone(), self.checks.clone(), self.config.clone());
        match method {
            "resolve" => {
                let job = match values.text(0).as_str() {
                    "check" => AutomationAgentJob::Check,
                    "naming" => AutomationAgentJob::Naming,
                    _ => AutomationAgentJob::Drafting,
                };
                Answer::later(async move {
                    Ok(match agent.resolve(&config, job).await {
                        Ok(agent) => json!({
                            "ok": true,
                            "agentName": agent.agent_name,
                            "cliPath": agent.cli_path,
                            "model": agent.model,
                            "effort": agent.effort,
                            "account": agent.account.map(|account| json!({ "id": account.id, "env": account.env })),
                            "display": agent.adapter.display_name(),
                        }),
                        Err(gap) => {
                            json!({ "ok": false, "reason": gap.reason, "cause": gap.cause })
                        }
                    })
                })
            }
            "unavailable" => {
                // The app no longer has this function. Its answer is the gap of a check, and the recording holds that.
                Answer::later(
                    async move { Ok(json!(checks.gap(&config).await.map(|gap| gap.reason))) },
                )
            }
            "name" => {
                let (prompt, call): (String, Value) = (values.get(0), values.get(1));
                let text = |key: &str| call[key].as_str().map(str::to_owned);
                let call = NamingCall {
                    project_id: text("projectId"),
                    job: serde_json::from_value::<BackgroundCallJob>(call["job"].clone()).unwrap(),
                    task_id: text("taskId"),
                };
                Answer::later(async move {
                    let resolved = agent.resolve(&config, AutomationAgentJob::Drafting).await;
                    let resolved = resolved.map_err(|gap| gap.reason)?;
                    Ok(json!(agent.run_naming_call(&resolved, prompt, call).await?))
                })
            }
            "check" => {
                let input = values.get(0);
                let limits: Option<Limits> = values.get(1);
                let limits = limits.unwrap_or_default();
                let limits = ConditionCheckLimits {
                    signal: limits
                        .signal
                        .map(|name| self.signal(&name).signal().clone()),
                    timeout_ms: limits.timeout_ms,
                };
                let changes: Value = values.get(2);
                let text = |key: &str, usual: &str| match changes.get(key) {
                    Some(value) => value.as_str().map(str::to_owned),
                    None => Some(usual.to_owned()),
                };
                let call = ConditionCheckCall {
                    project_id: text("projectId", "project"),
                    task_id: text("taskId", "task"),
                    swimlane_id: text("swimlaneId", "column"),
                    job: match text("job", "condition_check").as_deref() {
                        Some("workflow_step") => ConditionCheckJob::WorkflowStep,
                        _ => ConditionCheckJob::ConditionCheck,
                    },
                };
                Answer::later(async move {
                    Ok(match checks.check(config, input, limits, call).await {
                        Ok(answered) => json!({
                            "ok": true,
                            "answers": answered.answers,
                            "agentName": answered.agent_name,
                            "callId": answered.call_id,
                        }),
                        Err(gap) => {
                            let mut outcome =
                                json!({ "ok": false, "reason": gap.reason, "cause": gap.cause });
                            if let Some(call_id) = gap.call_id {
                                outcome["callId"] = json!(call_id);
                            }
                            outcome
                        }
                    })
                })
            }
            "abort" => {
                self.signal(&values.text(0)).abort();
                Answer::Nothing
            }
            "reply" => self.end(values.get(0), Ok(values.text(1))),
            "fail" => {
                let is_abort = values.get::<Option<String>>(2).is_some();
                let error: Failure = if is_abort {
                    AbortError.into()
                } else {
                    values.text(1).into()
                };
                self.end(values.get(0), Err(error))
            }
            "usage" => {
                (self.held.borrow_mut()[values.get::<usize>(0)].on_usage)(values.get(1));
                Answer::Nothing
            }
            other => panic!("no method {other}"),
        }
    }

    fn end(&self, index: usize, answer: Result<String, Failure>) -> Answer {
        let end = self.held.borrow_mut()[index].end.take().unwrap();
        assert!(end.send(answer).is_ok());
        Answer::Nothing
    }
}

#[test]
fn the_automation_agent_is_found_the_same() {
    replay("automation-agent", app, TestApp::call);
}

#[test]
fn a_naming_run_is_written_down_the_same() {
    replay("naming-call", app, TestApp::call);
}

#[test]
fn conditions_are_checked_the_same() {
    replay("condition-check", app, TestApp::call);
}

#[test]
fn a_reply_that_leaves_some_out_is_logged_the_same() {
    for case in cases("unanswered-warning") {
        let positions: Vec<usize> = case.argument(0);
        let (call_id, reply, consequence): (String, String, String) =
            (case.argument(1), case.argument(2), case.argument(3));
        case.assert_returns(&unanswered_warning(
            &positions,
            &call_id,
            &reply,
            &consequence,
        ));
    }
}

/// An agent's account has secrets in its environment, so an agent that lands in a log shows its name alone.
#[test]
fn an_agent_that_is_written_to_a_log_shows_neither_its_path_nor_its_account() {
    use futures_util::FutureExt as _;
    let bench = Bench::new();
    let account = json!({ "id": "account-nine", "env": { "SIGN_IN_VARIABLE": "made-up" } });
    let world = World {
        agents: vec![FakeAgent {
            accounts: Some("folder".to_owned()),
            ..FakeAgent::default()
        }],
        account: Some(serde_json::from_value(account).unwrap()),
        ..World::default()
    };
    let app = app(&bench, world);
    let resolving = app.agent.resolve(&app.config, AutomationAgentJob::Check);
    let found = resolving.now_or_never().expect("nothing to wait for");
    let Ok(agent) = found else { panic!("no agent") };
    assert!(agent.account.is_some());
    let written = format!("{agent:?}");
    assert!(written.contains("fake"), "{written}");
    for hidden in ["/bin/", "account-nine", "SIGN_IN_VARIABLE"] {
        assert!(!written.contains(hidden), "{written}");
    }
}

/// A task that moved while the agent was looked for is not asked about.
#[test]
fn a_check_that_is_called_off_while_its_agent_is_looked_for_asks_nothing() {
    let bench = Bench::new();
    let app = app(&bench, World::default());
    let stop = AbortController::new();
    *app.stop_at_detect.borrow_mut() = Some(stop.clone());
    let input = serde_json::from_value(json!({
        "task": { "title": "Retry", "description": "", "labels": [], "prUrl": null, "prState": null,
            "prMergeReadiness": null },
        "column": "Review", "trigger": "turn_end", "move": null, "agentReply": null,
        "rows": [{ "automationId": "row", "name": "Row", "condition": "It is clean" }],
    }))
    .unwrap();
    let limits = ConditionCheckLimits {
        signal: Some(stop.signal().clone()),
        timeout_ms: None,
    };
    let call = ConditionCheckCall {
        project_id: Some("project".to_owned()),
        task_id: Some("task".to_owned()),
        swimlane_id: Some("column".to_owned()),
        job: ConditionCheckJob::ConditionCheck,
    };
    let mut check = pin!(app.checks.check(app.config.clone(), input, limits, call));
    let mut context = Context::from_waker(Waker::noop());
    let Poll::Ready(Err(gap)) = check.as_mut().poll(&mut context) else {
        panic!("the check goes on");
    };
    assert_eq!(
        gap.reason,
        "The condition check was stopped because the task moved on."
    );
    let events = bench.events();
    assert!(!events.iter().any(|event| event[0] == "ask"), "{events:?}");
}

/// A reply about a workflow asks only what is missing, which starts no agent. Kept as the answer for the next step, it
/// would judge that step without an effort for five minutes.
#[test]
fn asking_what_is_missing_leaves_the_effort_levels_to_the_next_run() {
    use futures_util::FutureExt as _;
    let bench = Bench::new();
    let world = World {
        agents: vec![FakeAgent {
            capabilities: Some(json!({ "model": false, "effort": true, "defaultEffort": "low" })),
            discover: Some([json!({ "effortLevels": ["low", "high"] })].into()),
            ..FakeAgent::default()
        }],
        ..World::default()
    };
    let app = app(&bench, world);
    let gap = || {
        let gap = app.agent.gap(&app.config, AutomationAgentJob::Check);
        gap.now_or_never().expect("nothing to wait for")
    };
    let started = || {
        let events = bench.events();
        let started = events.iter().filter(|event| event[0] != "elapsed");
        started.map(|event| event[0].clone()).collect::<Vec<_>>()
    };
    assert!(gap().is_none());
    assert_eq!(started(), ["detect"]);

    let resolving = app.agent.resolve(&app.config, AutomationAgentJob::Check);
    let agent = resolving.now_or_never().expect("nothing to wait for");
    assert_eq!(agent.ok().unwrap().effort.as_deref(), Some("low"));
    assert_eq!(started(), ["detect", "discover"]);

    assert!(gap().is_none());
    assert!(started().is_empty());
}
