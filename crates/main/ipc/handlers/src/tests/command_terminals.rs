//! `fixtures/record/command-terminals.ts`

mod ready;
pub(super) mod terminal_world;

use std::cell::{OnceCell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::FutureExt as _;
use futures_util::future::LocalBoxFuture;
use kangentic_accounts::moves::session_move::RestartOutcome;
use kangentic_agent_common::platform::Platform;
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_launch::launch::ShimLauncher;
use kangentic_agent_launch::plan_approval::PlanApprovalSpawns;
use kangentic_analytics::analytics::handled_report::ChokepointReporter;
use kangentic_i18n::Locale;
use kangentic_ipc_task_lifecycle::app::AgentSessionReport;
use kangentic_ipc_task_lifecycle::command_terminals::command_terminal_background_session::EndedCommandTerminals;
use kangentic_ipc_task_lifecycle::command_terminals::command_terminal_browser::{
    CommandTerminalBrowserCleanup, CommandTerminalBrowserParts, TerminalStarts,
};
use kangentic_ipc_task_lifecycle::command_terminals::command_terminal_history::{
    CommandTerminalHistory, CommandTerminalHistoryParts,
};
use kangentic_ipc_task_lifecycle::command_terminals::remote_command_terminals::{
    RemoteCommandTerminalParts, RemoteCommandTerminals,
};
use kangentic_pty_lifecycle::lifecycle::adapter_lifecycle::CommandHolds;
use kangentic_remote_hosts::hosting::program_update::Restartability;
use kangentic_shared_domain::pty::PTY_HOST_LOST_EXIT_CODE;
use kangentic_shared_types::{SpawnSessionInputRestoredGrid, SpawnTransientSessionInput, ipc};
use kangentic_transition_engine::sessions::session_disk::SessionDisk;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::runtime::Runtime;

use super::ask::{One, Said, ask, named};
use super::bench::{Answer, Bench, Values, replay};
use super::board::quiet_when_nothing;
use super::cases;
use super::command_terminals::terminal_world::{
    DiskWork, Events, FakeAgents, FakeGit, FakeHosts, FakeSessions, FakeSettings, HistoryApp,
    NoPrograms, NoReports, asks_disk, is_slash_command, with,
};
use super::fake_disk::FakeDisk;
use super::world::{FakeApp, World};
use crate::accounts::AgentMove;
use crate::app::{Background as _, Failure, Sessions};
use crate::command_terminals::{
    CommandTerminalParts, CommandTerminalRestoreStart, CommandTerminalSlots,
    CommandTerminalStartError, CommandTerminals, EndedForRestart, LostCommandTerminal,
    StartAgainOptions, StartCommandTerminalInput, TerminalRestartEnd,
};
use crate::register_all::messages as handlers;
use kangentic_port_fixtures::{Case, Log};

#[derive(Deserialize)]
struct TerminalWorld {
    #[serde(flatten)]
    app: World,
    #[serde(default)]
    files: BTreeMap<String, String>,
}

struct App {
    fake: Rc<FakeApp>,
    runtime: Rc<Runtime>,
    sessions: Rc<FakeSessions>,
    remotes: Rc<RemoteCommandTerminals>,
    slots: Rc<CommandTerminalSlots>,
    terminals: Rc<CommandTerminals>,
    ended: Rc<RefCell<Option<EndedForRestart>>>,
    lost: RefCell<Vec<LostCommandTerminal>>,
}

fn app(bench: &Rc<Bench>, world: TerminalWorld, platform: Platform) -> App {
    let fake = FakeApp::new(bench, world.app);
    let disk = Arc::new(FakeDisk::default());
    let folders: Option<Vec<String>> = fake.quiet("paths", "");
    for folder in folders.unwrap_or_else(|| vec!["/p".to_owned()]) {
        disk.put_folder(&folder);
    }
    for (path, text) in world.files {
        disk.put(&path, text);
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .max_blocking_threads(1)
        .enable_time()
        .build();
    let runtime = Rc::new(runtime.unwrap());
    let background = Rc::new(DiskWork {
        bench: bench.clone(),
        runtime: runtime.clone(),
    });
    let events = Rc::new(Events::default());
    let agents = Rc::new(FakeAgents(fake.clone()));
    let settings = Rc::new(FakeSettings(fake.clone()));
    let sessions = Rc::new(FakeSessions {
        fake: fake.clone(),
        events: events.clone(),
        ready_shell: Rc::default(),
        claimed_shells: Rc::default(),
    });
    let history_app = Rc::new(HistoryApp {
        fake: fake.clone(),
        terminals: OnceCell::new(),
    });
    let history = CommandTerminalHistory::new(CommandTerminalHistoryParts {
        sessions: fake.clone(),
        events: events.clone(),
        databases: fake.clone(),
        stamps: bench.clone(),
        app: history_app.clone(),
        reports: fake.clone(),
        background: background.clone(),
        timers: bench.timers.clone(),
        locale: Rc::new(|| Locale::En),
    });
    history.start();
    let slots = CommandTerminalSlots::new(settings.clone());
    let browsers = CommandTerminalBrowserCleanup::install(CommandTerminalBrowserParts {
        sessions: fake.clone(),
        events,
        starts: slots.clone(),
        browsers: fake.clone(),
        window: fake.clone(),
        pop_outs: fake.clone(),
        repos: fake.repos(),
        app: fake.clone(),
        reports: fake.clone(),
        background: background.clone(),
        timers: bench.timers.clone(),
    });
    let remotes = RemoteCommandTerminals::new(RemoteCommandTerminalParts {
        repos: fake.repos(),
        hosts: fake.clone(),
        sessions: sessions.clone(),
        agents: agents.clone(),
        history: history.clone(),
        app: fake.clone(),
        reports: fake.clone(),
        background: background.clone(),
        platform,
    });
    let off_main = Arc::new(OffMain::new(Arc::new(NoPrograms), platform, None));
    let feature = fake.clone();
    let terminals = CommandTerminals::new(CommandTerminalParts {
        repos: fake.repos(),
        sessions: sessions.clone(),
        agents: agents.clone(),
        clis: fake.clone(),
        hosts: Rc::new(FakeHosts(fake.clone())),
        accounts: fake.clone(),
        background_stops: fake.clone(),
        ended: EndedCommandTerminals {
            agents,
            settings: settings.clone(),
            sessions: fake.clone(),
            accounts: fake.clone(),
        },
        settings,
        git: Rc::new(FakeGit(fake.clone())),
        disk: SessionDisk {
            files: disk.clone(),
            platform,
        },
        shims: Arc::new(ShimLauncher::new(
            off_main,
            disk,
            Arc::new(Environment::default),
            platform,
        )),
        holds: Rc::new(CommandHolds {
            plan_approvals: Arc::new(PlanApprovalSpawns::new()),
            reporter: Arc::new(ChokepointReporter::new("handler_step", Arc::new(NoReports))),
            settle_host_files: Box::new(|_| {}),
        }),
        is_slash_command: Rc::new(is_slash_command),
        tool_server: fake.clone(),
        prompts: fake.clone(),
        openings: fake.clone(),
        remotes: remotes.clone(),
        history,
        browsers,
        slots: slots.clone(),
        reaps: fake.clone(),
        launches: fake.clone(),
        feature_used: Rc::new(move |used| feature.bench.log(json!(["feature", used]))),
        app: fake.clone(),
        reports: fake.clone(),
        background,
        timers: bench.timers.clone(),
        locale: Rc::new(|| Locale::En),
    });
    let _ = history_app.terminals.set(Rc::downgrade(&terminals));
    App {
        fake,
        runtime,
        sessions,
        remotes,
        slots,
        terminals,
        ended: Rc::default(),
        lost: RefCell::default(),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Input {
    #[serde(flatten)]
    asked: SpawnTransientSessionInput,
    #[serde(default)]
    unattended: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct How {
    process_tag: Option<String>,
    grid: Option<SpawnSessionInputRestoredGrid>,
    account_id: Option<String>,
    prompt: Option<String>,
    session_start_context: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Again {
    account_id: Option<String>,
    prompt: Option<String>,
    session_start_context: Option<String>,
}

fn said<Done: Serialize>(done: Result<Done, Failure>) -> Result<Value, Failure> {
    Ok(json!(done?))
}

fn asks_safe(fake: &Rc<FakeApp>) -> impl Fn() -> bool + use<> {
    let fake = fake.clone();
    move || {
        fake.tell::<Option<bool>>("still-safe", json!([]))
            .unwrap_or(true)
    }
}

fn starts(app: &App, method: &str, values: &Values<'_>) -> Option<Answer> {
    let (fake, terminals) = (app.fake.clone(), app.terminals.clone());
    let work: LocalBoxFuture<'static, Result<Value, Failure>> = match method {
        "start" => {
            let Input { asked, unattended } = values.get(0);
            let how: Option<How> = values.get(1);
            let how = how.map(|how| CommandTerminalRestoreStart {
                process_tag: how.process_tag,
                grid: how.grid,
                account_id: how.account_id,
                prompt: how.prompt,
                session_start_context: how.session_start_context,
                reservation: None,
            });
            Box::pin(async move {
                let input = StartCommandTerminalInput { asked, unattended };
                let started = terminals.start(input, how).await;
                if let Err(error) = &started
                    && let Some(refused) = error.downcast_ref::<CommandTerminalStartError>()
                {
                    fake.bench
                        .log(json!(["refused", refused.name(), refused.code()]));
                }
                said(started)
            })
        }
        "spawn" => {
            let input = values.get(0);
            Box::pin(async move { said(terminals.spawn_transient(input).await) })
        }
        "restart-on" => {
            let session_id = values.text(0);
            let to = AgentMove {
                account_id: values.text(1),
                prompt: values.get(2),
                still_safe: Rc::new(asks_safe(&fake)),
                session_start_context: values.get(3),
            };
            Box::pin(async move {
                Ok(json!(match terminals.restart_on(&session_id, to).await? {
                    RestartOutcome::Moved => "moved",
                    RestartOutcome::Deferred => "deferred",
                    RestartOutcome::Failed => "failed",
                }))
            })
        }
        "start-again" => {
            let Again {
                account_id,
                prompt,
                session_start_context,
            } = values.get(0);
            let options = StartAgainOptions {
                account_id,
                prompt,
                session_start_context,
            };
            let ended = app.ended.borrow().clone().unwrap();
            Box::pin(async move {
                let started = ended.start_with(options).await;
                let started = started.map(
                    |started| json!({ "sessionId": started.session_id, "accountId": started.account_id }),
                );
                Ok(json!(started))
            })
        }
        _ => return None,
    };
    Some(Answer::Later(asks_disk(&app.runtime, work)))
}

fn restores(app: &App, method: &str, values: &Values<'_>) -> Option<Answer> {
    let terminals = app.terminals.clone();
    let project_id: Value = values.get(0);
    let project_id = project_id.as_str().unwrap_or_default().to_owned();
    let work: LocalBoxFuture<'static, Result<Value, Failure>> = match method {
        "claim" => {
            terminals.claim_restore(&project_id);
            return Some(Answer::Nothing);
        }
        "skip-restore" => {
            terminals.skip_restore(&project_id);
            return Some(Answer::Nothing);
        }
        "forget" => {
            terminals.forget_restore(&project_id);
            return Some(Answer::Nothing);
        }
        "start-restore" => Box::pin(async move {
            terminals.start_restore(&project_id).await;
            Ok(Value::Null)
        }),
        "restore-lost" => {
            let lost = app.lost.borrow().clone();
            Box::pin(async move {
                terminals.restore_lost(&project_id, &lost).await;
                Ok(Value::Null)
            })
        }
        "wait" => {
            let project_id = values.get(0);
            Box::pin(async move { said(terminals.restore_wait(&project_id).await) })
        }
        _ => return None,
    };
    Some(Answer::Later(asks_disk(&app.runtime, work)))
}

/// The pty host went down with this terminal.
fn lose(app: &App, session_id: &str) -> Value {
    let row = Sessions::get(&*app.fake, session_id).unwrap();
    let row = with(
        &row,
        json!({ "status": "exited", "exitCode": PTY_HOST_LOST_EXIT_CODE }),
    );
    app.sessions.drop_session(session_id);
    app.sessions.events.removed(&row);
    let Some(lost) = app.terminals.claim_lost(Some(&row)) else {
        return Value::Null;
    };
    app.lost.borrow_mut().push(lost.clone());
    let (ended, left) = (lost.ended, lost.leftovers);
    assert_eq!(ended.cwd, left.project_path);
    json!([
        lost.agent_session_id,
        lost.session_id,
        lost.slot,
        lost.is_claimed,
        ended.agent_name,
        ended.cwd,
        ended.cli_target,
        left.id,
        left.title,
        left.wsl_distros
    ])
}

/// The message through its handler. `None` for what a window cannot send, such as a number for a name.
fn sent(app: &App, method: &str, values: &Values<'_>) -> Option<Answer> {
    let row: &[(&str, usize)] = &[("projectId", 0), ("agentSessionId", 1)];
    let (name, names) = match method {
        "list" => (ipc::COMMAND_TERMINAL_HISTORY_LIST, &[("projectId", 0)][..]),
        "search-rows" => (
            ipc::COMMAND_TERMINAL_HISTORY_SEARCH,
            &[("projectId", 0), ("query", 1)][..],
        ),
        "rename-row" => (
            ipc::COMMAND_TERMINAL_HISTORY_RENAME,
            &[("projectId", 0), ("agentSessionId", 1), ("name", 2)][..],
        ),
        "remove-row" => (ipc::COMMAND_TERMINAL_HISTORY_REMOVE, row),
        "set-branch" => (
            ipc::SESSION_SET_TRANSIENT_BRANCH,
            &[("sessionId", 0), ("branch", 1)][..],
        ),
        "rename-terminal" => (
            ipc::SESSION_RENAME_TRANSIENT,
            &[("sessionId", 0), ("name", 1)][..],
        ),
        "send-prompt" => (
            ipc::SESSION_SEND_BOARD_PROMPT,
            &[("sessionId", 0), ("promptId", 1)][..],
        ),
        "kill" => (
            ipc::SESSION_KILL_TRANSIENT,
            &[("sessionId", 0), ("options", 1)][..],
        ),
        "inject" => (ipc::SESSION_INJECT_SETTINGS, &[("input", 0)][..]),
        "wait" => (ipc::COMMAND_TERMINAL_RESTORE_WAIT, &[("projectId", 0)][..]),
        _ => return None,
    };
    let register = |to: &mut One| handlers::command_terminals(to, &app.terminals);
    let said = ask(register, 1, name, named(values, names))?;
    let now = |said: Said| Answer::Now(said.now_or_never().unwrap());
    Some(match method {
        "rename-row" | "remove-row" | "rename-terminal" => now(said),
        "set-branch" | "kill" => quiet_when_nothing(now(said)),
        "wait" => Answer::Later(asks_disk(&app.runtime, said)),
        _ => Answer::later(said),
    })
}

fn messages(app: &App, method: &str, values: &Values<'_>) -> Option<Answer> {
    let terminals = app.terminals.clone();
    let [first, second, third]: [Value; 3] = std::array::from_fn(|index| values.get(index));
    Some(match method {
        "list" => Answer::later(async move { said(terminals.history_list(&first).await) }),
        "search-rows" => {
            Answer::later(async move { said(terminals.history_search(&first, &second).await) })
        }
        "rename-row" => Answer::Now(said(terminals.history_rename(&first, &second, &third))),
        "remove-row" => Answer::Now(said(terminals.history_remove(&first, &second))),
        "set-branch" => {
            terminals.set_transient_branch(&values.text(0), &values.text(1));
            Answer::Nothing
        }
        "rename-terminal" => Answer::Now(Ok(json!(terminals.rename_transient(&first, &second)))),
        "send-prompt" => {
            Answer::later(async move { said(terminals.send_board_prompt(&first, &second).await) })
        }
        "kill" => {
            let is_respawn = second["respawn"] == json!(true);
            match terminals.kill_transient(&values.text(0), is_respawn) {
                Ok(()) => Answer::Nothing,
                Err(error) => Answer::Now(Err(error)),
            }
        }
        "inject" => {
            let answer = json!(terminals.inject_settings(&values.get(0)));
            Answer::later(async { Ok(answer) })
        }
        _ => return None,
    })
}

fn call(app: &App, method: &str, values: &Values<'_>) -> Answer {
    let (fake, terminals) = (&app.fake, &app.terminals);
    if let Some(answer) = sent(app, method, values) {
        return answer;
    }
    if let Some(answer) = starts(app, method, values) {
        return answer;
    }
    if let Some(answer) = restores(app, method, values) {
        return answer;
    }
    if let Some(answer) = messages(app, method, values) {
        return answer;
    }
    Answer::Now(Ok(match method {
        "now" => {
            fake.now_answers(&values.text(0), values.get(1));
            return Answer::Nothing;
        }
        "sql" => {
            fake.execute(&values.text(0), &values.text(1));
            return Answer::Nothing;
        }
        "rows" => fake.rows(
            "p",
            "SELECT * FROM command_terminal_history ORDER BY agent_session_id",
        ),
        "live" => {
            let rows = Sessions::list(&**fake).into_iter();
            rows.map(|row| json!([row.id, row.command_terminal_slot.flatten(), row.status]))
                .collect()
        }
        "remotes" => json!(app.remotes.list("p").unwrap()),
        "slot-starting" => json!(app.slots.is_slot_starting(&values.text(0), &values.text(1))),
        "restartability" => json!(match terminals.restartability(&values.text(0)) {
            Restartability::Restart => "restart",
            Restartability::Unused => "unused",
            Restartability::Unresumable => "unresumable",
        }),
        "end-for-restart" => {
            let still_safe = asks_safe(fake);
            let ended = terminals.end_for_restart(&values.text(0), &|| Ok(still_safe()));
            match ended.unwrap() {
                TerminalRestartEnd::Deferred => json!("deferred"),
                TerminalRestartEnd::Failed => json!("failed"),
                TerminalRestartEnd::Ended(ended) => {
                    use kangentic_ipc_task_lifecycle::agents::program_update_sessions::EndedRestart;
                    let account_id = ended.account_id();
                    *app.ended.borrow_mut() = Some(ended);
                    json!({ "accountId": account_id })
                }
            }
        }
        "give-up" => {
            use kangentic_ipc_task_lifecycle::agents::program_update_sessions::EndedRestart;
            app.ended.borrow().as_ref().unwrap().give_up();
            return Answer::Nothing;
        }
        "lose" => lose(app, &values.text(0)),
        "link" => {
            app.sessions.events.link(&values.text(0), values.get(1));
            return Answer::Nothing;
        }
        "tell-conversation" => {
            let session_id = values.text(0);
            let session = Sessions::get(&**fake, &session_id);
            app.sessions.events.conversation(AgentSessionReport {
                session_id: &session_id,
                task_id: session.as_ref().map_or("gone", |session| &session.task_id),
                project_id: "p",
                agent_session_id: &values.text(1),
            });
            return Answer::Nothing;
        }
        _ => unreachable!("{method}"),
    }))
}

fn replay_terminals(fixture: &str, platform: Platform) {
    replay(fixture, |bench, world| app(bench, world, platform), call);
}

#[test]
fn terminals_start() {
    replay_terminals("command-terminal-starts", Platform::Linux);
}

#[test]
fn a_start_checks_its_branch_out() {
    replay_terminals("command-terminal-checkouts", Platform::Linux);
}

#[test]
fn a_conversation_goes_on() {
    replay_terminals("command-terminal-resumes", Platform::Linux);
}

#[test]
fn a_saved_prompt_opens_a_terminal() {
    replay_terminals("command-terminal-prompts", Platform::Linux);
}

#[test]
fn terminals_on_a_host() {
    replay_terminals("command-terminal-hosts", Platform::Linux);
}

#[test]
fn messages_of_the_panel() {
    replay_terminals("command-terminal-messages", Platform::Linux);
}

#[test]
fn a_terminal_starts_again_in_its_slot() {
    replay_terminals("command-terminal-restarts", Platform::Linux);
}

#[test]
fn terminals_come_back() {
    replay_terminals("command-terminal-restores", Platform::Linux);
}

#[test]
fn terminals_on_windows() {
    replay_terminals("command-terminal-windows", Platform::Windows);
}

/// Why a terminal did not start again is in the log, with the start of its conversation's id.
#[test]
fn the_log_says_why_a_terminal_did_not_come_back_to_its_slot() {
    let log = Log::listen();
    replay_terminals("command-terminal-restarts", Platform::Linux);
    for said in [
        "aaaaaaaa did not start again: ",
        "aaaaaaaa could not be claimed to restart it in its slot",
        "aaaaaaaa lost its slot while restarting: ",
    ] {
        log.assert_says(&[said], &[]);
    }
}

#[test]
fn the_log_says_that_leftovers_are_reaped_once_more_and_when() {
    let log = Log::listen();
    replay_terminals("command-terminal-restores", Platform::Linux);
    log.assert_says(&["reap did not finish: reaping once more in 60 s"], &[]);
}

/// The first recorded case of a fixture that has a step `wanted`.
fn case_with(fixture: &str, wanted: impl Fn(&[Value]) -> bool) -> (TerminalWorld, Vec<Vec<Value>>) {
    let found = cases(fixture).into_iter().find(|case| {
        let steps = case.argument::<Vec<Vec<Value>>>(1);
        steps.iter().any(|step| wanted(step))
    });
    let case = found.unwrap();
    (case.argument(0), case.argument(1))
}

/// Does one step of a recording, as far as it can go.
fn drive(bench: &Rc<Bench>, app: &App, step: &[Value]) {
    let method = step[0].as_str().unwrap();
    if method == "tick" {
        bench.tick(step[1].as_f64().unwrap());
    } else if let Answer::Later(work) = call(app, method, &Values::of(&step[1..])) {
        bench.spawn(Box::pin(async move {
            // What it answers is in the recording's own test.
            drop(work.await);
        }));
    }
    bench.settle();
}

/// A terminal whose host cannot say what it runs is not brought back: its conversation could go on there.
// runs-here: every agent, terminal and host is a fake that writes down what it was asked.
#[test]
fn a_lost_terminal_that_nobody_can_hold_is_left_out_of_the_restore() {
    let (world, steps) = case_with("command-terminal-restores", |step| step[0] == "lose");
    let bench = Bench::new();
    let app = app(&bench, world, Platform::Linux);
    for step in steps.iter().take_while(|step| step[0] != "lose") {
        drive(&bench, &app, step);
    }
    let unreadable = json!({ "$throws": "The projects cannot be read" });
    app.fake.now_answers("remote-ids", unreadable);
    let log = Log::listen();

    let lost = steps.iter().find(|step| step[0] == "lose").unwrap();
    drive(&bench, &app, lost);

    assert!(app.lost.borrow().is_empty());
    let said = [
        "could not be held for its restore",
        "The projects cannot be read",
    ];
    log.assert_says(&said, &[]);
}

/// Its agent moved the conversation on, and nobody can say whether a terminal of the host has the one it moved to.
// runs-here: every agent, terminal and host is a fake that writes down what it was asked.
#[test]
fn a_conversation_that_moved_where_nobody_can_look_starts_no_terminal_and_can_be_tried_again() {
    let moved = |case: &Case| {
        case.argument::<Value>(0)
            .to_string()
            .contains("background-of")
    };
    let case = cases("command-terminal-resumes").into_iter().find(moved);
    let case = case.unwrap();
    let bench = Bench::new();
    let app = app(&bench, case.argument(0), Platform::Linux);
    let unreadable = json!({ "$throws": "The projects cannot be read" });
    // The first look is for the conversation that was asked for.
    let looks = json!({ "$each": [null, unreadable, null] });
    app.fake.now_answers("remote-ids", looks);
    let resume = &case.argument::<Vec<Vec<Value>>>(1)[0];
    let asked_for = resume[1]["resumeAgentSessionId"].clone();
    app.fake.now_answers("background-of", asked_for.clone());
    let started = |step: &[Value]| {
        let Answer::Later(work) = call(&app, "start", &Values::of(&step[1..])) else {
            panic!("a start takes time");
        };
        let answer = Rc::<RefCell<Option<Result<Value, String>>>>::default();
        let told = answer.clone();
        bench.spawn(Box::pin(async move {
            told.replace(Some(work.await.map_err(|error| error.to_string())));
        }));
        bench.settle();
        let answer = answer.take();
        let events = bench.events();
        let mut spawns = events.iter().filter(|event| event[0] == "spawn");
        let conversation = spawns
            .next()
            .map(|event| event[1]["agentSessionId"].clone());
        (answer.unwrap(), conversation)
    };

    let refused = Err("The projects cannot be read".to_owned());
    assert_eq!(started(resume), (refused, None));
    let (again, conversation) = started(resume);
    assert!(again.is_ok(), "{again:?}");
    let moved_to = "bbbbbbbb-0000-4000-8000-000000000002";
    assert_ne!(asked_for, moved_to);
    assert_eq!(conversation, Some(json!(moved_to)));
}

/// An update of a host's program hands each terminal back the login to start on.
// runs-here: every agent, terminal and host is a fake that writes down what it was asked.
#[test]
fn a_terminal_that_an_update_ended_starts_again_on_the_login_that_is_named() {
    use kangentic_ipc_task_lifecycle::agents::program_update_sessions::EndedRestart;

    let (world, _) = case_with("command-terminal-restarts", |step| {
        step[0] == "end-for-restart"
    });
    let bench = Bench::new();
    let app = app(&bench, world, Platform::Linux);
    drive(&bench, &app, &[json!("end-for-restart"), json!("s")]);
    let ended = app.ended.borrow().clone().unwrap();
    bench.events();

    let again = Box::pin(async move { ended.start_again(Some("named")).await.unwrap() });
    bench.spawn(asks_disk(&app.runtime, again));
    bench.settle();

    let events = bench.events();
    let asked_for =
        |event: &Value| (&event[0], &event[2]) == (&json!("resolve-account"), &json!("named"));
    assert!(events.iter().any(asked_for), "{events:?}");
}

/// The wait for a host's terminals reads their rows when the link drops. A read that fails is
/// reported.
// runs-here: every agent, terminal and host is a fake that writes down what it was asked.
#[test]
fn a_dropped_link_with_rows_that_cannot_be_read_is_reported() {
    let drops =
        |step: &[Value]| (&step[0], step.get(2)) == (&json!("link"), Some(&json!("reconnecting")));
    let (world, steps) = case_with("command-terminal-hosts", drops);
    let bench = Bench::new();
    let app = app(&bench, world, Platform::Linux);
    for step in steps.iter().take_while(|step| step[0] != "link") {
        drive(&bench, &app, step);
    }
    app.fake.execute("p", "DROP TABLE remote_command_terminals");
    bench.events();

    let link = [json!("link"), json!("host"), json!("reconnecting")];
    drive(&bench, &app, &link);

    let events = bench.events();
    let reported = |event: &Value| {
        (&event[0], &event[3]["step"]) == (&json!("report"), &json!("restore_remote_wait"))
    };
    assert!(events.iter().any(reported), "{events:?}");
}

/// A start that got no answer keeps its row until the host says that the terminal is not there.
// runs-here: every agent, terminal and host is a fake that writes down what it was asked.
#[test]
fn a_failed_start_on_a_host_is_settled_for_the_listeners_of_the_app() {
    use crate::register_all::listeners::{RemoteRows as _, RowsOfHosts};
    use kangentic_workflows::app::Projects;

    let (world, steps) = case_with("command-terminal-hosts", |step| step[0] == "start");
    let bench = Bench::new();
    let app = app(&bench, world, Platform::Linux);
    let start = steps.iter().find(|step| step[0] == "start").unwrap();
    drive(&bench, &app, start);
    assert_eq!(app.remotes.list("p").unwrap().len(), 1);
    drive(&bench, &app, &[json!("now"), json!("snapshot"), json!([])]);
    let session_id = app.remotes.list("p").unwrap()[0].session_id.clone();
    let project = Projects::get(&*app.fake, "p").unwrap().unwrap();
    let rows = RowsOfHosts {
        terminals: app.remotes.clone(),
        background: bench.clone(),
    };

    rows.settle_failed(project, session_id);
    bench.settle();

    assert_eq!(app.remotes.list("p").unwrap().len(), 0);
}
