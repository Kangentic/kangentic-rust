//! `fixtures/record/accounts.ts`, and `fixtures/newer/record.ts`. The parts of `kangentic-accounts` run for real on a runtime of this thread, whose
//! clock only a step moves.

pub(super) mod account_world;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

use futures_util::FutureExt as _;
use kangentic_accounts::homes::folder::{AccountFolders, FolderHost};
use kangentic_accounts::login::LoginMachine;
use kangentic_accounts::moves::task_switch::{
    SwitchRefusal, TaskAccountSwitchResult, switch_task_account,
};
use kangentic_accounts::report::AccountReports;
use kangentic_accounts::service::SpawnRequest;
use kangentic_accounts::service::config_changed::AccountsConfigChanges;
use kangentic_agent_common::Platform;
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_common::utility_process::off_main_pty::PtyEvent;
use kangentic_automations::turn_end::{RecapKind, RecapTurns};
use kangentic_diagnostics::logs::project_log::current_project_log;
use kangentic_ipc_task_lifecycle::app::TaskLocks;
use kangentic_port_fixtures::Case;
use kangentic_port_fixtures::keep_every_line;
use kangentic_pty_sessions::events::{Events, ManagerEvent, TurnEnded};
use kangentic_pty_sessions::manager::AccountHome;
use kangentic_shared_types::{Session, ipc};
use serde_json::{Value, json};
use tokio::runtime::Handle;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::subscriber::set_default;
use tracing::{Metadata, Subscriber};

use super::accounts::account_world::{
    Agents, HeldRefreshes, Homes, JsonOn, LiveSessions, NothingRead, OfThisThread, Rows, Starts,
    Terminals, Time, Watches, boot_settled, fake, lock, use_app,
};
use super::ask::{One, Said, ask, named};
use super::bench::{Answer, Bench, NOW, Values, sorted};
use super::board::{quiet_when_nothing, said, soon};
use super::cases;
use super::fake_disk::FakeDisk;
use super::small::wait;
use super::world::{FakeApp, World};
use crate::accounts::{AccountMessages, AccountOutside, AccountParts};
use crate::app::{Background, Failure};
use crate::register_all::detached::detach;
use crate::register_all::messages as handlers;
use crate::tasks::task_lifecycle_lock::TaskLifecycleLocks;

/// `namesOf`: calls each new id by when it was first seen.
#[derive(Default)]
struct Names(Vec<(String, String)>);

impl Names {
    fn name(&mut self, id: String) -> String {
        if let Some((_, name)) = self.0.iter().find(|(known, _)| *known == id) {
            return name.clone();
        }
        let is_id = id.len() == 36 && id.split('-').map(str::len).eq([8, 4, 4, 4, 12]);
        if !is_id {
            return id;
        }
        let kind = if id.starts_with("00000000-") {
            "new"
        } else {
            "login"
        };
        let count = self
            .0
            .iter()
            .filter(|(_, name)| name.starts_with(kind))
            .count();
        let name = format!("{kind}-{}", count + 1);
        self.0.push((id, name.clone()));
        name
    }

    fn named(&mut self, value: Value) -> Value {
        match value {
            Value::String(text) => json!(self.name(text)),
            Value::Array(items) => items.into_iter().map(|item| self.named(item)).collect(),
            Value::Object(members) => {
                let members = members.into_iter();
                Value::Object(
                    members
                        .map(|(key, member)| (key, self.named(member)))
                        .collect(),
                )
            }
            other => other,
        }
    }

    fn id_of(&self, value: &Value) -> Value {
        let known = self
            .0
            .iter()
            .find(|(_, name)| Some(&**name) == value.as_str());
        known.map_or_else(|| value.clone(), |(id, _)| json!(id))
    }
}

struct App {
    fake: Rc<FakeApp>,
    messages: Rc<AccountMessages>,
    sessions: Rc<LiveSessions>,
    locks: Rc<TaskLifecycleLocks>,
    recaps: Rc<RecapTurns>,
    config_changes: Arc<AccountsConfigChanges>,
    rows: Arc<Rows>,
    terminals: Terminals,
    watches: Watches,
    disk: Arc<FakeDisk>,
    held: HeldRefreshes,
    time: Time,
}

fn app(bench: &Rc<Bench>, case: &Case) -> App {
    let start: jiff::Timestamp = NOW.parse().unwrap();
    let time = Time(Arc::new(AtomicI64::new(start.as_millisecond())));
    let fake = FakeApp::new(bench, case.argument::<World>(0));
    use_app(Some(fake.clone()));
    let statements: Option<String> = fake.quiet("account-rows", "");
    let rows = Arc::new(Rows::new(time.clone(), &statements.unwrap_or_default()));
    let (disk, held) = (Arc::new(FakeDisk::of(case)), HeldRefreshes::default());
    let writer = Arc::new(JsonOn(disk.clone()));
    let clock = Arc::new(time.clone());
    let host = FolderHost {
        disk: disk.clone(),
        writer: writer.clone(),
        open_reads: Arc::new(NothingRead),
        clock: clock.clone(),
        platform: Platform::Linux,
        environment: Environment::new(),
        temp_folder: "/tmp".to_owned(),
        home_folder: "/home/dev".to_owned(),
    };
    let here = Arc::new(OfThisThread);
    let reports = AccountReports::new(here.clone(), here.clone(), Platform::Linux);
    let outside = AccountOutside {
        rows: rows.clone(),
        agents: Arc::new(Agents::new()),
        settings: here.clone(),
        homes: Arc::new(Homes {
            folders: AccountFolders::new(host, Handle::current()),
            held: held.clone(),
        }),
        machine: here.clone(),
        writer,
        inherited: Arc::default(),
        environment: Arc::new(Environment::new),
        scheduling_gap: here.clone(),
        clock,
        reports: Arc::new(reports),
        boot_settled: Arc::new(boot_settled),
        homes_settled: Arc::new(|| Box::pin(async {})),
        platform: Platform::Linux,
        config_dir: "/config".to_owned(),
    };
    let (locks, starts) = (
        Rc::new(TaskLifecycleLocks::default()),
        Rc::new(Starts(fake.clone())),
    );
    let (recaps, config_changes) = (
        RecapTurns::new(bench.timers.clone()),
        Arc::new(AccountsConfigChanges::default()),
    );
    let sessions = Rc::new(LiveSessions {
        fake: fake.clone(),
        events: Events::default(),
        home_of: RefCell::default(),
    });
    let parts = AccountParts {
        sessions: sessions.clone(),
        task_restarts: starts.clone(),
        agent_restarts: starts.clone(),
        locks: locks.clone(),
        repos: fake.repos(),
        recaps: recaps.clone(),
        retrieval: here,
        key_files: starts,
        window: fake.clone(),
        push_log: fake.clone(),
        config_changes: config_changes.clone(),
        background: bench.clone(),
        runtime: Handle::current(),
    };
    let (terminals, watches) = (Terminals::default(), Watches::default());
    let (opened, watching) = (terminals.clone(), watches.clone());
    let login = LoginMachine {
        platform: Platform::Linux,
        home_folder: "/home/dev".to_owned(),
        environment: Arc::new(Environment::new),
        open_terminal: Arc::new(move |file, arguments, options| {
            opened.open(file, arguments, options)
        }),
    };
    let watch = Box::new(move |path: &str, on_change| Ok(watching.watch(path, on_change)));
    App {
        messages: AccountMessages::new(parts, outside, login, watch),
        fake,
        sessions,
        locks,
        recaps,
        config_changes,
        rows,
        terminals,
        watches,
        disk,
        held,
        time,
    }
}

fn switched(answer: TaskAccountSwitchResult) -> Value {
    match answer {
        TaskAccountSwitchResult::Switched {
            account_name,
            agent,
        } => {
            json!({ "ok": true, "accountName": account_name, "agent": agent })
        }
        TaskAccountSwitchResult::Refused {
            reason,
            runnable,
            current,
        } => {
            let mut told = json!({ "ok": false, "reason": reason.as_str(), "runnable": runnable, "current": current });
            if let SwitchRefusal::Full { frees_at } = reason {
                told["freesAt"] = json!(frees_at);
            }
            told
        }
    }
}

fn event(values: &Values<'_>) -> ManagerEvent {
    let mut event: Value = values.get(1);
    let members = event.as_object_mut().unwrap();
    members.entry("ts").or_insert(json!(1));
    ManagerEvent::Event {
        session_id: values.text(0),
        event: Box::new(serde_json::from_value(event).unwrap()),
    }
}

fn turn_ended(session_id: String) -> ManagerEvent {
    ManagerEvent::TurnEnded(Box::new(TurnEnded {
        session_id,
        task_id: "t".to_owned(),
        project_id: "p".to_owned(),
        agent_session_id: None,
        isolated_swimlane_id: None,
        turn_started_at: None,
        work_serial: 0,
        transcript_anchor: None,
        held_reported: false,
    }))
}

fn any_session(id: &str) -> Session {
    let session = json!({
        "id": id, "taskId": "t", "projectId": "p", "pid": null, "status": "exited", "shell": "bash", "cwd": "/p",
        "startedAt": "t", "exitCode": 0, "resuming": false, "agentSessionId": null, "accountId": null,
    });
    serde_json::from_value(session).unwrap()
}

/// The message through its handler. `None` for what a window cannot send, such as a number for an id.
fn sent(app: &App, method: &str, values: &Values<'_>) -> Option<Answer> {
    let account: &[(&str, usize)] = &[("accountId", 0)];
    let login: &[(&str, usize)] = &[("loginId", 0)];
    let (name, names) = match method {
        "list" => (ipc::ACCOUNTS_LIST, &[][..]),
        "start-login" => (ipc::ACCOUNTS_START_LOGIN, &[("request", 0)][..]),
        "backlog" => (ipc::ACCOUNTS_LOGIN_BACKLOG, login),
        "input" => (
            ipc::ACCOUNTS_LOGIN_INPUT,
            &[("loginId", 0), ("data", 1)][..],
        ),
        "resize" => (
            ipc::ACCOUNTS_LOGIN_RESIZE,
            &[("loginId", 0), ("cols", 1), ("rows", 2)][..],
        ),
        "cancel" => (ipc::ACCOUNTS_CANCEL_LOGIN, login),
        "add-key-file" => (ipc::ACCOUNTS_ADD_KEY_FILE, &[("agent", 0)][..]),
        "remove" => (ipc::ACCOUNTS_REMOVE, account),
        "reorder" => (
            ipc::ACCOUNTS_REORDER,
            &[("agent", 0), ("orderedIds", 1)][..],
        ),
        "switch-to" => (ipc::ACCOUNTS_SWITCH_TO, account),
        "refresh" => (ipc::ACCOUNTS_REFRESH_USAGE, &[][..]),
        "check-plan" => (ipc::ACCOUNTS_CHECK_PLAN, account),
        _ => return None,
    };
    let register = |to: &mut One| handlers::accounts(to, &app.messages);
    let said = ask(register, 1, name, named(values, names))?;
    let now = |said: Said| Answer::Now(said.now_or_never().unwrap());
    Some(match method {
        "backlog" | "remove" => now(said),
        "input" | "resize" | "cancel" | "reorder" => quiet_when_nothing(now(said)),
        _ => Answer::later(said),
    })
}

/// The messages themselves.
fn message(app: &App, method: &str, values: &Values<'_>) -> Option<Answer> {
    if let Some(answer) = sent(app, method, values) {
        return Some(answer);
    }
    let messages = app.messages.clone();
    let value = |index: usize| -> Value { values.get(index) };
    let (first, second, third) = (value(0), value(1), value(2));
    Some(match method {
        "list" => soon(async move { messages.list().await }),
        "start-login" => soon(async move { messages.start_login(&first).await }),
        "backlog" => said(Ok(messages.login_backlog(&first))),
        "input" => {
            messages.login_input(&first, &second);
            Answer::Nothing
        }
        "resize" => {
            messages.login_resize(&first, &second, &third);
            Answer::Nothing
        }
        "cancel" => {
            messages.cancel_login(&first);
            Answer::Nothing
        }
        "add-key-file" => soon(async move { messages.add_key_file(&first).await }),
        "remove" => said(messages.remove(&first)),
        "reorder" => quiet_when_nothing(said(messages.reorder(&first, &second))),
        "switch-to" => soon(async move { messages.switch_to(&first).await }),
        "refresh" => {
            let refresh = messages.refresh_usage();
            soon(async move { Ok(refresh.await?) })
        }
        "check-plan" => soon(async move { messages.check_plan(&first).await }),
        _ => return None,
    })
}

fn call(app: &App, method: &str, values: &Values<'_>) -> Answer {
    if let Some(answer) = message(app, method, values) {
        return answer;
    }
    let bench = &app.fake.bench;
    match method {
        "now" => app.fake.now_answers(&values.text(0), values.get(1)),
        "accounts" => app.rows.execute(&values.text(0)),
        "stored" => return Answer::Now(Ok(app.rows.stored())),
        "switch-tool" => {
            let switcher = app.messages.task_switcher();
            let answer = switch_task_account(switcher.as_deref(), &values.text(0), &values.text(1));
            return said(answer.map(switched).map_err(Failure::from));
        }
        "spawn" => {
            let request = SpawnRequest {
                agent: values.text(0),
                ..SpawnRequest::default()
            };
            let resolved = app.messages.service().resolve_for_spawn(request);
            return soon(async move { Ok(resolved.await?.map(|account| account.id)) });
        }
        "home-of" => {
            let home_of = app.sessions.home_of.borrow();
            return said(Ok(match home_of.as_ref().unwrap()(&values.text(0)) {
                AccountHome::Default => None,
                AccountHome::At(path) => Some(path),
                AccountHome::Unknown => Some("unknown".to_owned()),
            }));
        }
        "settings-changed" => {
            app.fake.now_answers("account-settings", values.get(0));
            app.config_changes.note_accounts_config_changed();
        }
        "printed" => app
            .terminals
            .send(values.get(0), PtyEvent::Data(values.text(1))),
        "exited" => {
            let exit = PtyEvent::Exit {
                exit_code: 0,
                signal: None,
            };
            app.terminals.send(values.get(0), exit);
        }
        "file-changed" => app.watches.changed(&values.text(0)),
        "event" => drop(app.sessions.events.emit(&event(values))),
        "usage" => {
            let (session_id, usage) = (values.text(0), Box::new(values.get(1)));
            app.sessions
                .events
                .emit(&ManagerEvent::Usage { session_id, usage });
        }
        "activity" => {
            app.sessions.events.emit(&ManagerEvent::Activity {
                session_id: values.text(0),
                activity: values.get(1),
                reason: None,
            });
        }
        "turn-ended" => drop(app.sessions.events.emit(&turn_ended(values.text(0)))),
        "removed" => {
            let session_id = values.text(0);
            let session = Box::new(any_session(&session_id));
            app.sessions.events.emit(&ManagerEvent::SessionRemoved {
                session_id,
                session,
            });
        }
        "lock" => {
            let place = TaskLocks::lock(&*app.locks, &values.text(0));
            let (milliseconds, timers) = (values.get(1), bench.clone());
            detach(&**bench, async move {
                let _held = place.await;
                let _ = wait(&timers, milliseconds).await;
            });
        }
        "recap" => app.recaps.mark(&values.text(0), RecapKind::Return),
        "recap-of" => {
            let kind = app.recaps.kind(&values.text(0)).map(|kind| match kind {
                RecapKind::Return => "return",
                RecapKind::Expired => "expired",
            });
            return said(Ok(kind));
        }
        "recap-ends" => {
            let ended = app.recaps.ended(&values.text(0), values.get(1));
            return soon(async move { Ok(ended.await) });
        }
        "waits" => return said(Ok(app.messages.limit_wait()(&values.text(0)))),
        "stop" => app.messages.stop(),
        _ => unreachable!("{method}"),
    }
    Answer::Nothing
}

/// What a step led to: the questions, and the answers of calls by their number.
#[derive(Default)]
struct Happened {
    names: Names,
    events: Vec<Value>,
    answers: BTreeMap<usize, Value>,
}

/// Lets everything that can go on do so, on the runtime, on the threads that refresh folders, and in the app.
///
/// A refresh of the original works on a disk in memory, on its one thread, so it always ends at the same point among
/// the other answers. Here it runs on a thread that takes as long as the computer likes. So its answer is held until
/// nothing else happens, and the one asked for first is let go, one at a time. The recording of the sign-in that the
/// clock cancels has the scheduled read get to the new row before the sign-in removes it, and this gives that order.
async fn settle(app: &App, happened: &Rc<RefCell<Happened>>) {
    let mut quiet_rounds = 0;
    loop {
        for _ in 0..10 {
            tokio::task::yield_now().await;
        }
        app.fake.bench.settle();
        let mut happened = happened.borrow_mut();
        let events = app.fake.bench.events();
        quiet_rounds = if events.is_empty() {
            quiet_rounds + 1
        } else {
            0
        };
        for event in events {
            let event = happened.names.named(event);
            happened.events.push(event);
        }
        if quiet_rounds < 25 {
            continue;
        }
        let mut held = lock(&app.held);
        let Some(oldest) = held.front() else {
            break;
        };
        if oldest.is_done.load(Ordering::SeqCst) {
            if let Some(oldest) = held.pop_front() {
                let _unheard = oldest.answer.send(());
            }
            quiet_rounds = 0;
        } else {
            // Not an await: the paused clock of the runtime would move on by itself.
            std::thread::sleep(Duration::from_micros(100));
        }
    }
}

async fn step(app: &App, index: usize, step: &[Value], happened: &Rc<RefCell<Happened>>) {
    let bench = &app.fake.bench;
    let method = step[0].as_str().unwrap();
    if method == "tick" {
        let milliseconds = step[1].as_u64().unwrap();
        #[expect(clippy::cast_precision_loss, reason = "a short time")]
        bench.tick(milliseconds as f64);
        let passed = i64::try_from(milliseconds).unwrap();
        app.time.0.fetch_add(passed, Ordering::SeqCst);
        tokio::time::advance(Duration::from_millis(milliseconds)).await;
        return;
    }
    let values = step[1..].iter();
    let values: Vec<Value> = values
        .map(|value| happened.borrow().names.id_of(value))
        .collect();
    let answers = happened.clone();
    let ended = move |result: Result<Value, Failure>| {
        let mut happened = answers.borrow_mut();
        let event = match result {
            Ok(Value::Null) => json!(["done", index]),
            Ok(value) => json!(["answer", index, happened.names.named(value)]),
            Err(error) => json!(["threw", index, error.to_string()]),
        };
        happened.answers.insert(index, sorted(event));
    };
    match call(app, method, &Values::of(&values)) {
        Answer::Nothing => {}
        Answer::Now(result) => ended(result),
        Answer::Later(work) => bench.spawn(Box::pin(async move { ended(work.await) })),
    }
}

/// Puts why a session stays where it is among the events, with the project whose log gets the line.
struct StayedLines;

struct Message(String);

impl Visit for Message {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.0 = format!("{value:?}");
        }
    }
}

impl Subscriber for StayedLines {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _: &Id, _: &Record<'_>) {}

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, event: &tracing::Event<'_>) {
        let mut line = Message(String::new());
        event.record(&mut line);
        if line.0.starts_with("[ACCOUNTS] session ") {
            let project = current_project_log().map(|project| project.name.to_string());
            fake().bench.log(json!(["log", project, line.0]));
        }
    }

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}

async fn replay_case(case: &Case) {
    let bench = Bench::new();
    keep_every_line();
    let _listening = set_default(StayedLines);
    let app = app(&bench, case);
    let happened = Rc::new(RefCell::new(Happened::default()));
    let mut recorded = Vec::new();
    let is_in_order = case.raw_argument(0).unwrap().get("anyOrder").is_none();
    // The timers of the start count from here on.
    settle(&app, &happened).await;
    for (index, values) in case.argument::<Vec<Vec<Value>>>(1).iter().enumerate() {
        step(&app, index, values, &happened).await;
        settle(&app, &happened).await;
        let mut happened = happened.borrow_mut();
        let answers = std::mem::take(&mut happened.answers).into_values();
        let mut events = std::mem::take(&mut happened.events);
        // Not in the recording: an answer and the output come on two ways here, so an empty output says in the output
        // what the backlog has.
        let before = events.len();
        events
            .retain(|event| event[1] != json!(ipc::ACCOUNTS_LOGIN_OUTPUT) || event[3] != json!(""));
        let asks_for_backlog = values[0] == json!("backlog") && values[1].is_string();
        assert_eq!(before - events.len(), usize::from(asks_for_backlog));
        events.extend(answers);
        if !is_in_order {
            events.sort_by_cached_key(Value::to_string);
        }
        recorded.push(events);
    }
    app.messages.stop();
    use_app(None);
    case.assert_returns(&recorded);
    case.assert_files(&app.disk.files());
}

fn replay_accounts(fixture: &str) {
    for case in cases(fixture) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .start_paused(true)
            .build()
            .unwrap();
        runtime.block_on(replay_case(&case));
    }
}

// runs-here: its terminals, CLIs and disk are fakes, and `call` shares its name with a function the scan suspects
#[test]
fn the_cards_show_the_accounts_of_each_agent() {
    replay_accounts("account-cards");
}

// runs-here: its terminals, CLIs and disk are fakes, and `call` shares its name with a function the scan suspects
#[test]
fn a_sign_in_adds_an_account() {
    replay_accounts("account-sign-ins");
}

// runs-here: its terminals, CLIs and disk are fakes, and `call` shares its name with a function the scan suspects
#[test]
fn accounts_are_added_removed_and_ordered() {
    replay_accounts("account-edits");
}

// runs-here: its terminals, CLIs and disk are fakes, and `call` shares its name with a function the scan suspects
#[test]
fn a_plan_is_checked_when_the_user_asks() {
    replay_accounts("account-plan-checks");
}

// runs-here: its terminals, CLIs and disk are fakes, and `call` shares its name with a function the scan suspects
#[test]
fn a_refresh_reads_every_account_once() {
    replay_accounts("account-refreshes");
}

// runs-here: its terminals, CLIs and disk are fakes, and `call` shares its name with a function the scan suspects
#[test]
fn a_switch_moves_the_sessions_that_can_go() {
    replay_accounts("account-switches");
}

// runs-here: its terminals, CLIs and disk are fakes, and `call` shares its name with a function the scan suspects
#[test]
fn a_working_session_moves_between_two_tools() {
    replay_accounts("account-moves-between-tools");
}

// runs-here: its terminals, CLIs and disk are fakes, and `call` shares its name with a function the scan suspects
#[test]
fn a_session_at_its_limit_goes_on_elsewhere() {
    replay_accounts("newer/account-limits");
}

// runs-here: its terminals, CLIs and disk are fakes, and `call` shares its name with a function the scan suspects
#[test]
fn a_session_waits_at_its_limit_until_it_goes_on_or_the_app_ends() {
    replay_accounts("newer/account-waits");
}

// runs-here: its terminals, CLIs and disk are fakes, and `call` shares its name with a function the scan suspects
#[test]
fn an_account_without_a_plan_is_marked() {
    replay_accounts("newer/account-refusals");
}

// runs-here: its terminals, CLIs and disk are fakes, and `call` shares its name with a function the scan suspects
#[test]
fn sessions_follow_the_automatic_order() {
    replay_accounts("account-order-follows");
}

// runs-here: its terminals, CLIs and disk are fakes, and `call` shares its name with a function the scan suspects
#[test]
fn a_home_with_another_login_is_noticed() {
    replay_accounts("account-home-checks");
}

// runs-here: its terminals, CLIs and disk are fakes, and `call` shares its name with a function the scan suspects
#[test]
fn an_agent_switches_the_account_of_its_own_task() {
    replay_accounts("account-switch-tool");
}
