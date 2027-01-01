//! Runs of a column's rows, with made-up adapters and with the real ones, and what a run says afterwards.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::error::Error;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use futures_util::future::{Either, LocalBoxFuture, pending, select};
use indexmap::IndexMap;
use kangentic_activity_tracking::local_time::InvalidTime;
use kangentic_agent_common::Platform;
use kangentic_agent_common::process::{
    Child, ChildEvent, ChildHandle, ChildStdio, CliStopMode, ExitStatus, NodeError, Processes,
    Signal, SignalError, SignalTarget, SpawnOptions,
};
use kangentic_agent_common::shared::abort_utils::{AbortError, is_abort_error};
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_launch::prompt::TemplateVars;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails, ReportLevel};
use kangentic_database::project_in_memory_of_0_74_0;
use kangentic_db_repositories::{AutomationRunRepository, RepositoryError};
use kangentic_remote_hosts::files::host_script::{HostScriptResult, HostScriptRun};
use kangentic_remote_link::protocol::messages::HostCommandResult;
use kangentic_shared_content::automations::final_line_match::UserMessageRead;
use kangentic_shared_types::{
    AutomationConfig, AutomationRunFailure, AutomationRunFailureStatus, AutomationTrigger,
    AutomationType, ColumnAutomation, NotificationInput, StopScriptFailedEvent, Swimlane, Task,
};
use kangentic_workflows::WorkflowError;
use kangentic_workflows::app::{Database, Databases};
use rusqlite::Connection;
use rusqlite::types::ValueRef;
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value, json};
use tokio::sync::{mpsc, oneshot};

use super::bench::{Answer, Bench, Values, hold, replay};
use super::{TestStamps, cases};
use crate::adapters::{
    RunScriptAdapter, WebhookAdapter, WebhookRequest, WebhookResponse, Webhooks,
};
use crate::app::{
    AutomationNotices, ErrorFacts, Failure, FixedTags, InjectionReport, PasteErrors, Reports,
    StoppedTasks, TaskStop,
};
use crate::*;

/// What a part of the app does when it is asked.
#[derive(Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Reply {
    value: Value,
    fails: Option<String>,
    r#as: Option<String>,
    retry_after: Option<f64>,
    after: Option<f64>,
    heeds: bool,
    code: Option<String>,
    stage: Option<String>,
    before: bool,
    detail: Option<String>,
    sender: Option<String>,
    gone: bool,
}

/// The reader of conversations is not there now.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub(super) struct ReaderGone(String);

pub(super) type Replies = HashMap<String, VecDeque<Reply>>;

#[derive(Default, Deserialize)]
#[serde(default)]
struct World {
    replies: Replies,
    real: Vec<AutomationType>,
    only: Option<Vec<AutomationType>>,
    sql: Vec<String>,
    windows: bool,
}

/// `undefined` and `null` are two answers here.
#[expect(clippy::option_option, reason = "it is what the runner takes")]
fn present<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Option<String>>, D::Error> {
    Option::deserialize(deserializer).map(Some)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GivenGroup {
    automations: Vec<ColumnAutomation>,
    task: Task,
    column: Swimlane,
    trigger: AutomationTrigger,
    has: Vec<String>,
    variables: TemplateVars,
    budget: Option<f64>,
    #[serde(default)]
    delivered: HashMap<String, String>,
    #[serde(default)]
    suppress: bool,
    #[serde(default)]
    paused: bool,
    ending: Option<String>,
    #[serde(default)]
    answers: IndexMap<String, ConditionAnswer>,
    join: Option<ColumnAutomation>,
    unavailable: Option<String>,
    unavailable_call: Option<String>,
    #[serde(default, deserialize_with = "present")]
    #[expect(clippy::option_option, reason = "it is what the runner takes")]
    reply: Option<Option<String>>,
    user: Option<Value>,
    reports_user_messages: Option<bool>,
    hold: Option<String>,
    #[serde(default)]
    release: HashSet<String>,
}

/// An error of the paste engine, which another task ports.
#[derive(Debug, thiserror::Error)]
#[error("{message}")]
struct PasteFailure {
    message: String,
    /// What the paste engine says of it.
    detail: Option<String>,
    /// What the user who sent it reads.
    sender: Option<String>,
    wrote_nothing: bool,
}

/// The parts of the app: each is written down when it is asked, and answers what the world says.
#[derive(Clone)]
pub(super) struct Parts {
    bench: Rc<Bench>,
    replies: Rc<RefCell<Replies>>,
}

impl Parts {
    pub(super) fn new(bench: &Rc<Bench>, replies: Replies) -> Self {
        Self {
            bench: bench.clone(),
            replies: Rc::new(RefCell::new(replies)),
        }
    }

    pub(super) fn ask(
        &self,
        part: &str,
        values: impl IntoIterator<Item = Value>,
        signal: Option<AbortSignal>,
    ) -> LocalBoxFuture<'static, Result<Value, Failure>> {
        let mut event = vec![json!(part)];
        event.extend(values);
        self.bench.log(Value::Array(event));
        let next = self
            .replies
            .borrow_mut()
            .get_mut(part)
            .and_then(VecDeque::pop_front);
        let reply = next.unwrap_or_default();
        let time_is_up = reply.after.map(|milliseconds| {
            let (sender, time_is_up) = oneshot::channel();
            let delay = crate::runner::started::timer_delay(milliseconds);
            self.bench.timers.after(delay, move || _ = sender.send(()));
            time_is_up
        });
        Box::pin(async move {
            let waits = async {
                match time_is_up {
                    Some(time_is_up) => _ = time_is_up.await,
                    None if reply.heeds => pending().await,
                    None => {}
                }
            };
            if let Some(signal) = signal.filter(|_| reply.heeds) {
                if let Either::Right(_) = select(Box::pin(waits), signal.aborted()).await {
                    return Err(AbortError.into());
                }
            } else {
                waits.await;
            }
            match reply.fails {
                None => Ok(reply.value),
                Some(message) if reply.gone => Err(ReaderGone(message).into()),
                Some(message) => Err(match reply.r#as.as_deref() {
                    Some("retry") => AutomationError::Retryable {
                        message,
                        retry_after_seconds: reply.retry_after,
                    }
                    .into(),
                    Some("permanent") => AutomationError::Permanent(message).into(),
                    Some("timeout") => AutomationError::Timeout(message).into(),
                    Some("paste") => {
                        let detail =
                            "The message was pasted, but the agent showed no sign of taking it.";
                        PasteFailure {
                            message,
                            detail: Some(detail.to_owned()),
                            sender: None,
                            wrote_nothing: false,
                        }
                        .into()
                    }
                    None if reply.code.is_some() => PasteFailure {
                        message,
                        detail: reply.detail,
                        sender: reply.sender,
                        wrote_nothing: reply.before || reply.stage.as_deref() == Some("writing"),
                    }
                    .into(),
                    _ => message.into(),
                }),
            }
        })
    }
}

fn name_of(error: &(dyn Error + 'static)) -> &'static str {
    if let Some(error) = error.downcast_ref::<AutomationError>() {
        error.name().unwrap()
    } else if is_abort_error(error) {
        "AbortError"
    } else if error.is::<PasteFailure>() {
        "PasteSubmitError"
    } else if error.is::<RepositoryError>() {
        "SqliteError"
    } else if error.is::<InvalidTime>() {
        "RangeError"
    } else {
        "Error"
    }
}

impl Reports for Parts {
    fn report(
        &self,
        source: &'static str,
        error: &(dyn Error + 'static),
        tags: FixedTags<'_>,
        detail_tags: FixedTags<'_>,
    ) {
        let object = |tags: FixedTags<'_>| -> Map<String, Value> {
            let tags = tags.iter();
            tags.map(|(name, value)| ((*name).to_owned(), json!(value)))
                .collect()
        };
        let (name, message) = (name_of(error), error.to_string());
        let event = json!([
            "report",
            source,
            name,
            message,
            object(tags),
            object(detail_tags)
        ]);
        self.bench.log(event);
    }
}

impl PasteErrors for Parts {
    fn user_facing_detail(&self, error: &(dyn Error + 'static)) -> Option<String> {
        error.downcast_ref::<PasteFailure>()?.detail.clone()
    }

    fn reached_permission_prompt(&self, error: &(dyn Error + 'static)) -> bool {
        let paste = error.downcast_ref::<PasteFailure>();
        paste.is_some_and(|error| error.message == "The keys reached a prompt")
    }

    fn wrote_nothing(&self, error: &(dyn Error + 'static)) -> bool {
        let paste = error.downcast_ref::<PasteFailure>();
        paste.is_some_and(|error| error.wrote_nothing)
    }

    fn sender_message(&self, error: &(dyn Error + 'static)) -> Option<String> {
        error.downcast_ref::<PasteFailure>()?.sender.clone()
    }
}

impl Webhooks for Parts {
    fn send(
        &self,
        request: WebhookRequest,
    ) -> LocalBoxFuture<'static, Result<WebhookResponse, Failure>> {
        let headers: Map<String, Value> = request
            .headers
            .into_iter()
            .map(|(name, value)| (name, json!(value)))
            .collect();
        let asked = [
            json!(request.method),
            json!(request.url),
            headers.into(),
            json!(request.body),
        ];
        let answer = self.ask("fetch", asked, None);
        Box::pin(async move {
            let answer = answer.await?;
            Ok(WebhookResponse {
                status: answer["status"]
                    .as_u64()
                    .map_or(200, |status| status.try_into().unwrap()),
                retry_after: answer["retryAfter"].as_str().map(str::to_owned),
            })
        })
    }
}

/// An adapter that asks the world.
struct FakeAdapter(AutomationType, Parts);

impl AutomationAdapter for FakeAdapter {
    fn id(&self) -> AutomationType {
        self.0
    }

    fn execute(
        &self,
        config: AutomationConfig,
        context: RunContext,
    ) -> LocalBoxFuture<'static, Result<AutomationOutcome, Failure>> {
        let part = format!("execute {}", self.0.as_str());
        let values = [
            json!(config),
            json!(context.run_id),
            json!(context.automation_name),
        ];
        let answer = self.1.ask(&part, values, Some(context.signal));
        Box::pin(async move {
            let detail = answer.await?.as_str().unwrap_or("Done").to_owned();
            Ok(AutomationOutcome { detail })
        })
    }

    fn pending_prompt(&self, config: &AutomationConfig) -> Option<PendingPrompt> {
        if self.0 == AutomationType::SendMessage {
            crate::adapters::SendMessageAdapter.pending_prompt(config)
        } else {
            None
        }
    }
}

thread_local! {
    /// Where the made-up host writes. A host is asked from any thread, and here from one.
    static HOST_LOG: RefCell<Option<Rc<Bench>>> = const { RefCell::new(None) };
}

fn host_log(event: Value) {
    HOST_LOG.with_borrow(|bench| bench.as_ref().unwrap().log(event));
}

/// A script in the made-up host. Its number is there until the host says it never started.
struct FakeScript {
    pid: Mutex<Option<u32>>,
    exit: Mutex<ExitStatus>,
}

impl ChildHandle for FakeScript {
    fn pid(&self) -> Option<u32> {
        *self.pid.lock().unwrap()
    }

    fn exit_status(&self) -> ExitStatus {
        self.exit.lock().unwrap().clone()
    }

    fn write_stdin(&self, _: &[u8]) {}

    fn end_stdin(&self) {}

    fn kill(&self, _: Signal) -> bool {
        true
    }

    fn is_hosted(&self) -> bool {
        true
    }

    fn stop_tree(&self, mode: CliStopMode) {
        host_log(json!(["stop", mode.as_str()]));
    }
}

/// This computer, on which nothing may start.
struct NoProcesses;

impl Processes for NoProcesses {
    fn spawn(&self, command: &str, _: &[String], _: &SpawnOptions) -> Child {
        panic!("{command} was started outside of the host");
    }

    fn signal(&self, target: SignalTarget, signal: Option<Signal>) -> Result<(), SignalError> {
        let SignalTarget::Group(pid) = target else {
            panic!("one process of {target:?}");
        };
        host_log(json!([
            "signal",
            -i64::from(pid),
            signal.map(Signal::as_str)
        ]));
        Ok(())
    }
}

type Script = (Arc<FakeScript>, mpsc::UnboundedSender<ChildEvent>);

fn fake_host(script: Arc<Mutex<Option<Script>>>, platform: Platform) -> OffMain {
    let off_main = OffMain::new(Arc::new(NoProcesses), platform, None);
    off_main.set_cli_spawner(Some(Arc::new(move |command, args, options| {
        // The app that runs these tests may have set some of its own.
        let is_ours =
            |name: &str| name.starts_with("KANGENTIC_") && std::env::var_os(name).is_none();
        let env: IndexMap<_, _> = options
            .env
            .iter()
            .filter(|(name, _)| is_ours(name))
            .collect();
        let mut said = json!({
            "cwd": options.cwd,
            "env": env,
            "stdio": if options.stdio == ChildStdio::Ignore { "ignore" } else { "pipe" },
            "detached": options.detached,
            "outlivesApp": options.outlives_app,
            "userCommand": options.user_command,
        });
        if options.windows_verbatim_arguments {
            said["verbatim"] = json!(true);
        }
        host_log(json!(["script", command, args, said]));
        let (sender, events) = mpsc::unbounded_channel();
        let handle = Arc::new(FakeScript {
            pid: Mutex::new(Some(4242)),
            exit: Mutex::default(),
        });
        *script.lock().unwrap() = Some((handle.clone(), sender));
        Child { handle, events }
    })));
    off_main
}

const TASK: &str =
    "INSERT INTO tasks (id, title, display_id, swimlane_id, position, created_at, updated_at)
    VALUES ('task', 'T', 1, '00000000-0000-4000-8000-000000000001', 0, 't', 't')";

pub(super) fn database(
    stamps: &dyn kangentic_database::Stamps,
    statements: &[String],
) -> Rc<Connection> {
    let connection = project_in_memory_of_0_74_0(stamps).unwrap();
    connection.execute_batch(TASK).unwrap();
    for statement in statements {
        connection.execute_batch(statement).unwrap();
    }
    Rc::new(connection)
}

fn rows_of(connection: &Connection) -> Value {
    let columns =
        "id, automation_id, automation_name, type, trigger, status, detail, attempts, condition_met,
        condition_reason, final_line_met, final_line_reason, background_call_id";
    query(
        connection,
        &format!("SELECT {columns} FROM automation_runs ORDER BY rowid"),
    )
}

/// The rows of a query, by the names of their columns.
pub(super) fn query(connection: &Connection, sql: &str) -> Value {
    let mut statement = connection.prepare(sql).unwrap();
    let names: Vec<String> = statement.column_names().map(str::to_owned).collect();
    let rows = statement.query_map([], |row| {
        let member = |(index, name): (usize, &String)| {
            let value = match row.get_ref(index).unwrap() {
                ValueRef::Null => Value::Null,
                ValueRef::Integer(number) => json!(number),
                ValueRef::Text(text) => json!(str::from_utf8(text).unwrap()),
                other => panic!("{name} is {other:?}"),
            };
            (name.clone(), value)
        };
        Ok(Value::Object(
            names.iter().enumerate().map(member).collect(),
        ))
    });
    rows.unwrap().map(Result::unwrap).collect()
}

struct App {
    parts: Parts,
    database: Rc<Connection>,
    runner: AutomationRunner,
    groups: RefCell<Vec<AbortController>>,
    script: Arc<Mutex<Option<Script>>>,
}

/// The arguments of an injection report, as the original's own field says them.
pub(super) fn report_of(value: &Value) -> InjectionReport {
    InjectionReport {
        session_id: value["sessionId"].as_str().unwrap().to_owned(),
        outcome: serde_json::from_value(value["outcome"].clone()).unwrap(),
        reason: value["reason"].as_str().map(str::to_owned),
        may_have_reached_agent: value["textReachedAgent"] != json!(false),
    }
}

fn user_messages(value: &Value) -> UserMessageRead {
    UserMessageRead::Readable {
        messages: serde_json::from_value(value["messages"].clone()).unwrap(),
        carried_across_restart: value["carriedAcrossRestart"].as_bool().unwrap(),
        interrupted_after: None,
    }
}

fn exit_status(values: &Values<'_>) -> ExitStatus {
    ExitStatus {
        code: values.get(1),
        signal: values.get(2),
    }
}

impl App {
    fn new(bench: &Rc<Bench>, world: World) -> Self {
        HOST_LOG.set(Some(bench.clone()));
        let database = database(&**bench, &world.sql);
        let parts = Parts::new(bench, world.replies);
        let fake = Rc::new(parts.clone());
        let script = Arc::default();
        let platform = if world.windows {
            Platform::Windows
        } else {
            Platform::Linux
        };
        let run_script = RunScriptAdapter {
            find_helper: Rc::new(|| None),
            off_main: Arc::new(fake_host(Arc::clone(&script), platform)),
            platform,
            timers: bench.timers.clone(),
            background: bench.clone(),
        };
        let webhook = WebhookAdapter {
            webhooks: fake.clone(),
        };
        let mut registry = AutomationRegistry::new();
        for adapter in AutomationRegistry::with_all(run_script, webhook).list() {
            let id = adapter.id();
            if world.only.as_ref().is_some_and(|only| !only.contains(&id)) {
                continue;
            }
            registry
                .register(if world.real.contains(&id) {
                    adapter.clone()
                } else {
                    Rc::new(FakeAdapter(id, parts.clone()))
                })
                .unwrap();
        }
        Self {
            runner: AutomationRunner {
                registry: Rc::new(registry),
                databases: Rc::new(OneDatabase(database.clone())),
                timers: bench.timers.clone(),
                stamps: bench.clone(),
                sent_runs: Rc::new(SentMessageRuns::new(fake.clone())),
                paste_errors: fake.clone(),
                reports: fake,
            },
            parts,
            database,
            groups: RefCell::default(),
            script,
        }
    }

    fn context(&self, group: &GivenGroup) -> AutomationContext {
        let has = |part: &str| group.has.iter().any(|has| has == part);
        let column = |name: &str| {
            let mut column = group.column.clone();
            name.clone_into(&mut column.name);
            has("columns").then(|| Rc::new(column))
        };
        let ask = |part: &'static str| {
            let parts = self.parts.clone();
            move |values: Vec<Value>, signal| parts.ask(part, values, signal)
        };
        let (host, shell, deliver) = (ask("host"), ask("shell"), ask("deliver"));
        let (legacy, moves) = (ask("legacy"), ask("move"));
        let (notified, progress) = (self.parts.clone(), self.parts.bench.clone());
        AutomationContext {
            task: Rc::new(group.task.clone()),
            column: Rc::new(group.column.clone()),
            from_column: column("From"),
            to_column: column("To"),
            trigger: group.trigger,
            cwd: "/repo".to_owned(),
            project_id: "project".to_owned(),
            project_path: Some("/repo".to_owned()),
            project_name: has("columns").then(|| "Project".to_owned()),
            template_vars: group.variables.clone(),
            run_on_host: has("host").then(|| {
                Rc::new(move |run: HostScriptRun| {
                    let run = json!({
                        "script": run.script, "environment": run.environment, "timeoutMs": whole(run.timeout_ms),
                    });
                    let answer = host(vec![run], None);
                    Box::pin(async move {
                        let answer = answer.await?;
                        Ok(HostScriptResult {
                            result: HostCommandResult {
                                code: answer["code"].as_i64(),
                                stdout: String::new(),
                                stderr: String::new(),
                                timed_out: answer["timedOut"].as_bool().unwrap(),
                                error: answer["error"].as_str().map(str::to_owned),
                            },
                            omitted_variables: serde_json::from_value(answer["omittedVariables"].clone())?,
                        })
                    }) as LocalBoxFuture<'static, _>
                }) as Rc<_>
            }),
            shell: Rc::new(move |()| {
                let answer = shell(vec![], None);
                Box::pin(async move { Ok(answer.await?.as_str().unwrap_or("/bin/bash").to_owned()) })
            }),
            deliver_to_agent: Rc::new(move |delivery: MessageDelivery| {
                let values = vec![
                    json!(delivery.message),
                    json!(delivery.mode),
                    json!(delivery.run_id),
                ];
                let answer = deliver(values, Some(delivery.signal));
                Box::pin(async move { Ok(answer.await?.as_str().map(str::to_owned)) })
            }),
            show_notification: Rc::new(move |input| {
                notified.bench.log(json!(["notify", input]));
                let replies = notified.replies.borrow();
                let reply = replies.get("notify").and_then(VecDeque::front);
                match reply.and_then(|reply| reply.fails.clone()) {
                    Some(message) => Err(message.into()),
                    None => Ok(()),
                }
            }),
            legacy_spawn_agent: has("legacy").then(|| {
                Rc::new(move |config: AutomationConfig| {
                    let answer = legacy(vec![json!(config)], None);
                    Box::pin(async move { answer.await.map(drop) }) as LocalBoxFuture<'static, _>
                }) as Rc<_>
            }),
            move_task: has("move").then(|| {
                Rc::new(move |request: MoveRequest| {
                    let request = json!({
                        "column": request.column, "message": request.message, "reason": request.reason,
                        "runId": request.run_id,
                    });
                    let answer = moves(vec![request], None);
                    Box::pin(async move { Ok(answer.await?.as_str().unwrap().to_owned()) })
                        as LocalBoxFuture<'static, _>
                }) as Rc<_>
            }),
            on_progress: has("progress")
                .then(|| Rc::new(move |phase: &str| progress.log(json!(["progress", phase]))) as Rc<_>),
        }
    }

    fn run(&self, group: GivenGroup) -> Answer {
        let controller = AbortController::new();
        let context = Rc::new(self.context(&group));
        let has = |part: &str| group.has.iter().any(|has| has == part);
        let (starts, checks, joins) = (self.parts.clone(), self.parts.clone(), self.parts.clone());
        let options = RunAutomations {
            start_agent: has("start").then(|| {
                Rc::new(move |prompt: Option<PendingPrompt>| {
                    let answer = starts.ask("start", [json!(prompt)], None);
                    Box::pin(async move {
                        let withheld = answer.await?["withholdMessages"]
                            .as_str()
                            .map(str::to_owned);
                        Ok(AgentStartReport {
                            withhold_messages: withheld,
                        })
                    }) as LocalBoxFuture<'static, _>
                }) as StartAgent
            }),
            group_budget_ms: group.budget,
            already_delivered: group.delivered,
            suppress_agent_messages: group.suppress,
            agent_paused: group.paused,
            agent_ending_reason: group.ending,
            condition_answers: group.answers,
            check_conditions: has("check")
                .then(|| checker(checks, |row| json!([row.id, row.condition]))),
            join_condition: group.join.map(|row| JoinedCondition {
                row,
                on_answer: Rc::new(move |answer| joins.bench.log(json!(["joined", answer]))),
            }),
            condition_unavailable_reason: group.unavailable,
            condition_unavailable_call_id: group.unavailable_call,
            agent_reply: group.reply,
            user_message: group.user.as_ref().map(user_messages),
            reports_user_messages: group.reports_user_messages,
            hold_moves: group.hold,
            release_held_moves: group.release,
            ..RunAutomations::new(group.automations, context, controller.signal().clone())
        };
        self.groups.borrow_mut().push(controller);
        let runner = self.runner.clone();
        Answer::later(async move { Ok(json!(runner.run(options).await?)) })
    }

    fn call(&self, method: &str, values: &Values<'_>) -> Answer {
        let sent_runs = &self.runner.sent_runs;
        let runs = AutomationRunRepository::new(&self.database, &*self.runner.stamps);
        match method {
            "run" => return self.run(values.get(0)),
            "abort" => {
                let controller = self.groups.borrow()[values.get::<usize>(0)].clone();
                match values.get::<Option<String>>(1) {
                    Some(reason) => controller.abort_with(reason),
                    None => controller.abort(),
                }
            }
            "revise" => sent_runs.revise(&runs, &values.text(0), &report_of(&values.get(1))),
            "apply-parked" => sent_runs.apply_parked(&runs, &values.text(0)),
            "heard" => {
                let (database, stamps) = (self.database.clone(), self.runner.stamps.clone());
                let read_fails: bool = values.get(2);
                let with_runs: WithRuns = Box::new(move |write| {
                    if read_fails {
                        return Err("no database".into());
                    }
                    write(&AutomationRunRepository::new(&database, &*stamps));
                    Ok(())
                });
                let bench = self.parts.bench.clone();
                let heard: OnOutcome =
                    Box::new(move |report| bench.log(json!(["heard", report.outcome])));
                sent_runs.revising(with_runs, values.get(0), heard)(&report_of(&values.get(1)));
            }
            "rows" => {
                let rows = rows_of(&self.database);
                return Answer::later(async { Ok(rows) });
            }
            "emit" => {
                let script = self.script.lock().unwrap();
                let (handle, events) = script.as_ref().unwrap();
                // Nobody listens any more once the script has closed or failed.
                let emit = |event| _ = events.send(event);
                match values.text(0).as_str() {
                    "gone" => *handle.pid.lock().unwrap() = None,
                    "error" => emit(ChildEvent::Failed(NodeError {
                        message: values.text(1),
                        code: None,
                    })),
                    "exit" => {
                        *handle.exit.lock().unwrap() = exit_status(values);
                        emit(ChildEvent::Exit(exit_status(values)));
                    }
                    "close" => emit(ChildEvent::Close(exit_status(values))),
                    other => panic!("no event {other}"),
                }
            }
            other => panic!("no method {other}"),
        }
        Answer::Nothing
    }
}

/// A number as JavaScript writes it, without `.0`.
pub(super) fn whole(value: f64) -> Value {
    json!(kangentic_shared_types::Number::new(value))
}

fn checker(parts: Parts, shown: fn(&ColumnAutomation) -> Value) -> CheckConditions {
    Rc::new(move |rows, limits| {
        let rows: Value = rows.iter().map(shown).collect();
        let answer = parts.ask(
            "check",
            [rows, whole(limits.timeout_ms.unwrap())],
            limits.signal,
        );
        Box::pin(async move {
            let answer = answer.await?;
            Ok(if answer["ok"] == json!(true) {
                Ok(serde_json::from_value(answer["answers"].clone())?)
            } else {
                Err(ConditionsUnchecked {
                    reason: answer["reason"].as_str().unwrap().to_owned(),
                    call_id: answer["callId"].as_str().map(str::to_owned),
                })
            })
        })
    })
}

#[test]
fn a_columns_rows_run_the_same() {
    replay("runs", App::new, App::call);
}

#[test]
fn a_run_is_put_right_when_its_message_never_arrived() {
    replay("run-revisions", App::new, App::call);
    for case in cases("sent-run-revision") {
        let revision = sent_run_revision(&report_of(&case.argument(0)));
        case.assert_returns(
            &revision
                .map(|revision| json!({ "status": revision.status, "detail": revision.detail })),
        );
    }
}

#[test]
fn each_type_does_its_work() {
    replay("adapters", App::new, App::call);
}

// runs-here: the scripts are made up. Nothing is started, and no process gets a signal.
#[test]
fn a_script_runs_in_the_host_and_is_stopped_there() {
    replay("scripts", App::new, App::call);
    replay("scripts-on-windows", App::new, App::call);
}

#[test]
fn a_type_describes_itself_and_what_came_of_its_message() {
    for case in cases("automation-descriptions") {
        let (id, config): (AutomationType, AutomationConfig) = (case.argument(0), case.argument(1));
        let parts = Parts::new(&Bench::new(), Replies::default());
        case.assert_returns(&FakeAdapter(id, parts).describe(&config));
    }
    for case in cases("move-message") {
        let (name, outcome): (String, MoveMessageOutcome) = (case.argument(0), case.argument(1));
        case.assert_returns(&[
            move_message_pending_detail(&name),
            move_message_outcome_detail(&name, &outcome),
        ]);
    }
}

#[test]
fn a_type_is_registered_once() {
    let mut registry = AutomationRegistry::new();
    registry
        .register(Rc::new(crate::adapters::NotifyAdapter))
        .unwrap();
    let error = registry.register(Rc::new(crate::adapters::NotifyAdapter));
    assert_eq!(
        error.unwrap_err().to_string(),
        "Automation adapter 'notify' is already registered"
    );
}

#[derive(Deserialize)]
struct GateWorld {
    column: Swimlane,
    #[serde(default)]
    skip: bool,
    #[serde(default)]
    replies: Replies,
}

#[test]
fn a_columns_first_message_is_sent_to_the_same_tasks() {
    replay(
        "first-message-gate",
        |bench, world: GateWorld| {
            let parts = Parts::new(bench, world.replies);
            let controller = AbortController::new();
            let signal = Some(controller.signal().clone());
            let gate = Rc::new(create_first_message_gate(FirstMessageGateInput {
                column: &world.column,
                task: FirstMessageTask {
                    id: "task-0123".to_owned(),
                    priority: kangentic_shared_types::Number::new(2.0),
                    labels: vec!["ui".to_owned()],
                },
                skip: world.skip,
                check_alone: checker(parts, |row| json!(row)),
                signal,
                now: kangentic_database::Stamps::now(&**bench),
            }));
            (gate, controller)
        },
        |(gate, controller), method, values| match (method, &gate.join_condition) {
            ("abort", _) => {
                controller.abort();
                Answer::Nothing
            }
            ("resolve", _) => {
                let gate = gate.clone();
                Answer::later(async move { Ok(json!(gate.resolve().await?)) })
            }
            ("join", Some(joined)) => {
                let row = json!(joined.row);
                Answer::later(async { Ok(row) })
            }
            ("answer", Some(joined)) => {
                (joined.on_answer)(values.get(0));
                Answer::Nothing
            }
            _ => Answer::Nothing,
        },
    );
}

struct OneDatabase(Rc<Connection>);

impl Databases for OneDatabase {
    fn get(&self, _: &str) -> Result<Database, WorkflowError> {
        Ok(hold(&self.0))
    }

    fn existing(&self, project_id: &str) -> Result<Option<Database>, WorkflowError> {
        self.get(project_id).map(Some)
    }

    fn open(&self, project_id: &str) -> Option<Database> {
        self.get(project_id).ok()
    }

    fn peek(
        &self,
        _: &str,
        read: &mut dyn FnMut(&Connection) -> Result<(), WorkflowError>,
    ) -> Result<(), WorkflowError> {
        read(&self.0)
    }
}

#[derive(Default)]
struct Marks(RefCell<Vec<Value>>);

impl StoppedTasks for Marks {
    fn set_stopped(&self, task_id: &str, stop: Option<TaskStop>) {
        self.0.borrow_mut().push(json!([task_id, stop]));
    }
}

#[test]
fn a_task_is_marked_as_stopped_for_as_long() {
    for case in cases("stopped-mark") {
        let stamps = Rc::new(TestStamps::default());
        let marks = Rc::new(Marks::default());
        let stopped = StoppedMarks {
            databases: Rc::new(OneDatabase(database(
                &*stamps,
                &case.argument::<Vec<String>>(0),
            ))),
            stamps,
            tasks: marks.clone(),
        };
        stopped.refresh(&case.argument::<String>(1), "task");
        case.assert_returns(&*marks.0.borrow());
    }
}

struct FakeWindow {
    is_destroyed: bool,
    sent: Cell<u32>,
}

impl FailureWindow for FakeWindow {
    fn is_destroyed(&self) -> bool {
        self.is_destroyed
    }

    fn automation_run_failed(&self, _: &AutomationRunFailure) {
        self.sent.set(self.sent.get() + 1);
    }

    fn stop_script_failed(&self, _: &StopScriptFailedEvent) {}
}

#[test]
fn a_failed_row_is_told_of_once_a_minute() {
    for case in cases("failure-notices") {
        let bench = Bench::new();
        let notices = AutomationFailureNotices::new(bench.timers.clone());
        let windows = [false, true].map(|is_destroyed| FakeWindow {
            is_destroyed,
            sent: Cell::new(0),
        });
        let mut answered = Vec::new();
        for (state, project_id, automation_id, at) in
            case.argument::<Vec<(String, Option<String>, String, jiff::Timestamp)>>(0)
        {
            #[expect(clippy::cast_precision_loss, reason = "a date fits")]
            bench.tick(at.as_millisecond() as f64 - bench.timers.now_ms());
            let window = match state.as_str() {
                "open" => Some(&windows[0]),
                "closed" => Some(&windows[1]),
                _ => None,
            };
            let failure = AutomationRunFailure {
                run_id: String::new(),
                automation_id,
                automation_name: String::new(),
                column_name: String::new(),
                task_id: String::new(),
                task_title: String::new(),
                project_id: String::new(),
                status: AutomationRunFailureStatus::Failed,
                detail: None,
                run_again_offered: None,
            };
            let window = window.map(|window| window as &dyn FailureWindow);
            answered.push(notices.notify(window, project_id.as_deref(), &failure));
        }
        case.assert_returns(&json!([answered, windows[0].sent.get()]));
    }
}

struct FakeNotices {
    desktop_fails: bool,
    told: RefCell<Vec<&'static str>>,
}

impl AutomationNotices for FakeNotices {
    fn show_desktop(&self, _: &NotificationInput) -> Result<(), Failure> {
        self.told.borrow_mut().push("desktop");
        if self.desktop_fails {
            return Err("No desktop".into());
        }
        Ok(())
    }

    fn notify_phones(&self, _: &NotificationInput) -> Result<(), Failure> {
        self.told.borrow_mut().push("phones");
        Ok(())
    }
}

#[test]
fn a_notice_goes_to_the_desktop_and_then_to_the_phones() {
    for (desktop_fails, expected) in [(false, vec!["desktop", "phones"]), (true, vec!["desktop"])] {
        let notices = FakeNotices {
            desktop_fails,
            told: RefCell::default(),
        };
        let input = NotificationInput {
            title: "T".to_owned(),
            body: "B".to_owned(),
            project_id: "project".to_owned(),
            task_id: "task".to_owned(),
            event: None,
        };
        let shown = show_automation_notification(&notices, &input);
        assert_eq!(shown.is_err(), desktop_fails);
        assert_eq!(*notices.told.borrow(), expected);
    }
}

#[derive(Default)]
struct SentReports(Mutex<Vec<(String, Value)>>, Mutex<Vec<ReportLevel>>);

impl ErrorReports for SentReports {
    fn report_handled_error(&self, error: &Caught, details: ReportDetails) -> bool {
        let report = (error.to_string(), json!(details.tags));
        self.1.lock().unwrap().push(details.level);
        self.0.lock().unwrap().push(report);
        true
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

struct PlainFacts;

impl ErrorFacts for PlainFacts {
    fn caught(&self, error: &(dyn Error + 'static)) -> Caught {
        Caught::named("Error", &error.to_string())
    }
}

#[test]
fn what_the_machine_refused_goes_out_as_a_warning() {
    let sent = Arc::new(SentReports::default());
    let reports = ChokepointReports::new(sent.clone(), Rc::new(PlainFacts));
    let tags = [("step", "pty_grid_write")];
    reports.report_warning("handler_step", &*Failure::from("busy"), &tags, &[]);
    let tags = [("step", "another")];
    reports.report("handler_step", &*Failure::from("busy"), &tags, &[]);
    let levels = [ReportLevel::Warning, ReportLevel::Error];
    assert_eq!(*sent.1.lock().unwrap(), levels);
}

/// What it was told, with its tags.
#[derive(Default)]
struct WithoutLevels(RefCell<Vec<String>>);

impl Reports for WithoutLevels {
    fn report(
        &self,
        source: &'static str,
        error: &(dyn Error + 'static),
        tags: FixedTags<'_>,
        detail_tags: FixedTags<'_>,
    ) {
        let told = format!("{source} {error} {tags:?} {detail_tags:?}");
        self.0.borrow_mut().push(told);
    }
}

#[test]
fn a_warning_is_not_lost_on_whoever_knows_no_levels() {
    let reports = WithoutLevels::default();
    let (tags, details) = ([("step", "pty_grid_write")], [("try", "second")]);
    reports.report_warning("handler_step", &*Failure::from("busy"), &tags, &details);
    let told = r#"handler_step busy [("step", "pty_grid_write")] [("try", "second")]"#;
    assert_eq!(*reports.0.borrow(), [told]);
}

/// The titles are those of `automation-runner-report-behavior.test.ts`: only a defect is sent, and once.
#[test]
fn only_a_defect_is_reported_and_without_its_text() {
    let sent = Arc::new(SentReports::default());
    let reports = ChokepointReports::new(sent.clone(), Rc::new(PlainFacts));
    let errors: [Failure; 6] = [
        AutomationError::Permanent("secret".to_owned()).into(),
        AutomationError::Timeout("secret".to_owned()).into(),
        AutomationError::Aborted.into(),
        AbortError.into(),
        "secret".into(),
        "secret".into(),
    ];
    for error in &errors {
        reports.report(
            "automation_runner",
            &**error,
            &[
                ("automation_type", "webhook"),
                ("automation_trigger", "enter"),
            ],
            &[("attempts", "1")],
        );
    }
    let sent = sent.0.lock().unwrap();
    let tags = json!({
        "source": "automation_runner", "automation_type": "webhook", "automation_trigger": "enter",
        "attempts": "1", "error_name": "Error",
    });
    assert_eq!(
        *sent,
        [("Handled automation_runner failure: Error".to_owned(), tags)]
    );
}
