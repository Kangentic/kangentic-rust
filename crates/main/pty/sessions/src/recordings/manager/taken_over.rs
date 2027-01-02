//! A session whose agent works on while one manager goes and another comes. The original has nothing like it, so the
//! expected values are those the first manager had.

use std::collections::BTreeMap;
use std::future::Future;
use std::rc::Rc;

use kangentic_activity_engine::{Engine, EngineOptions};
use kangentic_pty_host::host_link::handover::{HANDOVER_NUMBER, LastNumbers};
use kangentic_pty_lifecycle::Platform;
use kangentic_pty_lifecycle::main_thread::SessionFiles as _;
use kangentic_shared_types::{ActivityState, SessionStatus};
use serde_json::{Value, json};
use tokio::task::LocalSet;

use super::World;
use crate::agent::SessionAgent;
use crate::events::{EventKind, ManagerEvent, Subscription};
use crate::manager::{HandedOverSession, SessionManager, StartError, StartInput, TakenOver};
use crate::testing::agent::FakeAgent;
use crate::testing::rest;

const ONE: &str = "session-one";
const EVENTS: &str = "/project/sessions/one/events.jsonl";
const STATUS: &str = "/project/sessions/one/status.json";
const TASK: &str = "00000001-0000-0000-0000-000000000000";

/// What one manager told of.
type Told = Rc<std::cell::RefCell<Vec<ManagerEvent>>>;

struct App {
    manager: Rc<SessionManager>,
    told: Told,
    _listening: Vec<Subscription>,
}

impl App {
    async fn start(world: &World) -> Self {
        let timers = world.fake.timers.clone();
        let built = world.build(|owner| Engine::new(owner, timers, EngineOptions::default()));
        let manager = built.await.manager;
        let told = Told::default();
        let kinds = [EventKind::TurnEnded, EventKind::Exit, EventKind::Activity];
        let listening = kinds.map(|kind| {
            let told = told.clone();
            manager
                .events()
                .on(kind, move |event| told.borrow_mut().push(event.clone()))
        });
        Self {
            manager,
            told,
            _listening: listening.into(),
        }
    }

    fn turn_ends(&self) -> Vec<Option<f64>> {
        let told = self.told.borrow();
        let ends = told.iter().filter_map(|event| match event {
            ManagerEvent::TurnEnded(ended) => Some(ended.turn_started_at.map(|at| at.get())),
            _ => None,
        });
        ends.collect()
    }

    fn exits(&self) -> Vec<i64> {
        let told = self.told.borrow();
        let exits = told.iter().filter_map(|event| match event {
            ManagerEvent::Exit { exit_code, .. } => Some(*exit_code),
            _ => None,
        });
        exits.collect()
    }

    fn activity(&self) -> Option<ActivityState> {
        self.manager.activity_cache().get(ONE).copied()
    }
}

fn agent(world: &World) -> Rc<dyn SessionAgent> {
    let agent: FakeAgent = serde_json::from_value(json!({
        "activity": "hooks", "reportsStart": true, "reads": true, "moves": [true],
    }))
    .unwrap();
    Rc::new(agent.in_story(&world.fake, &world.disk))
}

/// The agent's hooks write this.
fn hook(world: &World, event: Value) {
    let line = format!("{event}\n");
    world.disk.append(EVENTS, line.as_bytes()).unwrap();
}

fn start_of(world: &World, id: &str) -> StartInput {
    let input = json!({
        "id": id, "taskId": TASK, "projectId": "project-1", "cwd": "/project", "startPath": "board",
        "command": "claude --session-id abc", "agentSessionId": "abc", "agentName": "claude",
        "statusOutputPath": STATUS, "eventsOutputPath": EVENTS,
    });
    StartInput {
        input: serde_json::from_value(input).unwrap(),
        agent: Some(agent(world)),
        rebuild_command: None,
    }
}

/// An agent in the middle of a turn, and the app that started it.
async fn working(world: &World) -> App {
    let app = App::start(world).await;
    assert!(app.manager.spawn(start_of(world, ONE)).await.is_ok());
    world
        .host
        .tell(json!({ "type": "outputSeen", "sessionId": ONE, "chunks": 1 }));
    world
        .host
        .tell(json!({ "type": "agentOutput", "sessionId": ONE }));
    hook(world, json!({ "ts": 1, "type": "session_start" }));
    hook(world, json!({ "ts": 2, "type": "prompt" }));
    hook(
        world,
        json!({ "ts": 3, "type": "tool_start", "tool": "Bash", "toolId": "t-1" }),
    );
    let usage = json!({
        "model": { "id": "m-1", "displayName": "M" },
        "contextWindow": {
            "usedPercentage": 12, "usedTokens": 24_000, "cacheTokens": 0, "totalInputTokens": 24_000,
            "totalOutputTokens": 10, "contextWindowSize": 200_000,
        },
        "cost": { "totalCostUsd": 0.5, "totalDurationMs": 900 },
    });
    let usage = usage.to_string();
    kangentic_agent_common::files::Files::write(&*world.disk, STATUS, usage.as_bytes()).unwrap();
    world.fake.advance_on_local_set(2_000).await;
    assert_eq!(app.activity(), Some(ActivityState::Thinking));
    app
}

/// The first app goes. What it leaves passes through text, as it does on its way to the next.
fn leave(app: App) -> HandedOverSession {
    let handed_over = app.manager.hand_over(ONE).unwrap();
    let text = serde_json::to_string(&handed_over).unwrap();
    serde_json::from_str(&text).unwrap()
}

async fn take_over(world: &World, left: HandedOverSession) -> App {
    let app = App::start(world).await;
    app.manager.hold_kept(LastNumbers::default(), vec![left]);
    go_on(world, &app).await;
    app
}

async fn go_on(world: &World, app: &App) {
    let agent = agent(world);
    let taken_over = app.manager.take_over_kept(move |_| Some(agent.clone()));
    let taken_over = taken_over.await;
    assert_eq!(taken_over.sessions.len(), 1);
    assert_eq!(taken_over.sessions[0].id, ONE);
    assert!(taken_over.ended.is_empty());
}

/// How often the host was asked for a terminal since the log was read last.
fn starts(world: &World) -> usize {
    let asked = world.fake.log.take();
    let starts = |entry: &&Value| entry[1] == "ask" && entry[2] == "spawn";
    asked.iter().filter(starts).count()
}

fn play<F: Future<Output = ()>>(story: impl FnOnce(Rc<World>) -> F) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .unwrap();
    let files = [STATUS, EVENTS].map(|path| (path.to_owned(), String::new()));
    LocalSet::new().block_on(&runtime, async {
        let world = World::new(
            BTreeMap::from(files),
            Default::default(),
            None,
            Platform::Linux,
        );
        story(Rc::new(world)).await;
    });
}

#[test]
fn an_agent_in_the_middle_of_a_turn_goes_on_in_the_next_app() {
    play(|world| async move {
        let first = working(&world).await;
        let row = first.manager.sessions().get(ONE).unwrap();
        let (session, usage) = (row.to_session(), first.manager.usage_cache());
        let pid = row.pty.borrow().as_ref().unwrap().pid();
        drop(row);
        let left = leave(first);
        world.fake.advance_on_local_set(20_000).await;
        world.fake.log.take();

        let next = take_over(&world, left).await;
        let row = next.manager.sessions().get(ONE).unwrap();
        assert_eq!(row.to_session(), session);
        assert_eq!(row.pty.borrow().as_ref().unwrap().pid(), pid);
        assert_eq!(next.manager.usage_cache(), usage);
        assert_eq!(next.activity(), Some(ActivityState::Thinking));
        assert_eq!(starts(&world), 0, "an agent runs twice");

        // Its hooks are heard, and the tool that was open ends the way it would have.
        hook(
            &world,
            json!({ "ts": 4, "type": "tool_end", "tool": "Bash", "toolId": "t-1" }),
        );
        world.fake.advance_on_local_set(2_000).await;
        assert_eq!(next.activity(), Some(ActivityState::Thinking));
        assert!(next.turn_ends().is_empty());
        hook(&world, json!({ "ts": 5, "type": "idle" }));
        world.fake.advance_on_local_set(5_000).await;
        assert_eq!(next.activity(), Some(ActivityState::Idle));
        assert_eq!(next.turn_ends().len(), 1);

        world.host.end_terminal(ONE, json!(3), Value::Null);
        rest().await;
        assert_eq!(next.exits(), [3]);
        assert_eq!(row.status.get(), SessionStatus::Exited);
    });
}

#[test]
fn a_turn_that_ends_while_no_app_runs_ends_once_in_the_next() {
    play(|world| async move {
        let first = working(&world).await;
        let told = first.told.clone();
        let left = leave(first);
        hook(
            &world,
            json!({ "ts": 4, "type": "tool_end", "tool": "Bash", "toolId": "t-1" }),
        );
        hook(&world, json!({ "ts": 5, "type": "idle" }));
        world.fake.advance_on_local_set(20_000).await;
        let of_first = told.borrow().len();

        let next = take_over(&world, left).await;
        world.fake.advance_on_local_set(5_000).await;
        assert_eq!(next.activity(), Some(ActivityState::Idle));
        let ends = next.turn_ends();
        assert_eq!(ends.len(), 1, "{ends:?}");
        assert!(ends[0].is_some(), "the turn has its start");
        world.fake.advance_on_local_set(400_000).await;
        assert_eq!(next.turn_ends().len(), 1);
        assert_eq!(
            told.borrow().len(),
            of_first,
            "the first app heard of it too"
        );
    });
}

#[test]
fn a_line_that_is_half_written_is_read_by_the_next_app() {
    play(|world| async move {
        let first = working(&world).await;
        world
            .disk
            .append(EVENTS, br#"{ "ts": 4, "type": "tool_end", "tool""#)
            .unwrap();
        let left = leave(first);
        let rest_of_line = b": \"Bash\", \"toolId\": \"t-1\" }\n";
        world.disk.append(EVENTS, rest_of_line).unwrap();
        hook(&world, json!({ "ts": 5, "type": "idle" }));

        let next = take_over(&world, left).await;
        world.fake.advance_on_local_set(5_000).await;
        assert_eq!(next.turn_ends().len(), 1);
    });
}

#[test]
fn an_agent_that_ends_before_its_session_is_taken_over_is_heard_to_end() {
    play(|world| async move {
        let left = leave(working(&world).await);
        let next = App::start(&world).await;
        next.manager.hold_kept(LastNumbers::default(), vec![left]);
        world
            .host
            .tell(json!({ "type": "altScreen", "sessionId": ONE, "inAltScreen": true }));
        world.host.end_terminal(ONE, json!(1), Value::Null);
        rest().await;
        assert!(next.exits().is_empty());

        go_on(&world, &next).await;
        world.fake.advance_on_local_set(5_000).await;
        assert_eq!(next.exits(), [1]);
        let row = next.manager.sessions().get(ONE).unwrap();
        assert_eq!(row.status.get(), SessionStatus::Exited);
    });
}

/// A move, Resume, a tool and an automation all start an agent through the manager.
#[test]
fn a_task_gets_no_second_agent_before_its_own_is_taken_over() {
    play(|world| async move {
        let left = leave(working(&world).await);
        let next = App::start(&world).await;
        next.manager.hold_kept(LastNumbers::default(), vec![left]);
        world.fake.log.take();
        assert!(next.manager.has_live_or_starting_session(TASK));
        for hidden in [None, Some(true)] {
            let mut start = start_of(&world, "session-two");
            start.input.hidden_until_adopted = hidden;
            let refused = next.manager.spawn(start).await;
            assert!(matches!(refused, Err(StartError::AgentWorksOn)));
        }
        assert_eq!(starts(&world), 0, "an agent runs twice");

        go_on(&world, &next).await;
        assert!(next.manager.has_live_or_starting_session(TASK));
        // Once more, as when the app takes over twice.
        let agent = agent(&world);
        let again = next
            .manager
            .take_over_kept(move |_| Some(agent.clone()))
            .await;
        assert_eq!(again, TakenOver::default());
        assert_eq!(starts(&world), 0, "an agent runs twice");
    });
}

#[test]
fn an_agent_that_cannot_be_taken_over_ends_before_its_task_gets_another() {
    play(|world| async move {
        let left = leave(working(&world).await);
        let next = App::start(&world).await;
        next.manager.hold_kept(LastNumbers::default(), vec![left]);
        world.fake.log.take();
        // This version no longer knows the agent.
        let taking = next.manager.take_over_kept(|_| None);
        rest().await;
        let refused = next.manager.spawn(start_of(&world, "session-two")).await;
        assert!(matches!(refused, Err(StartError::AgentWorksOn)));
        world.fake.advance_on_local_set(2_000).await;
        let told = world.fake.log.take();
        let kills = |entry: &&Value| entry[1] == "post" && entry[2]["type"] == "kill";
        assert_eq!(told.iter().filter(kills).count(), 1, "{told:?}");
        world.host.end_terminal(ONE, json!(0), Value::Null);
        rest().await;
        let taken_over = taking.await;
        assert!(taken_over.sessions.is_empty());
        assert_eq!(taken_over.ended, [ONE]);

        assert!(!next.manager.has_live_or_starting_session(TASK));
        let resumed = next.manager.spawn(start_of(&world, "session-two")).await;
        assert!(resumed.is_ok());
        assert_eq!(starts(&world), 1);
    });
}

/// Each field of a value, by its path. A list counts by its first entry.
fn fields_of(value: &Value, path: &str, found: &mut Vec<String>) {
    let inner: Vec<(String, &Value)> = match value {
        Value::Object(fields) => fields
            .iter()
            .map(|(name, value)| (format!("{path}.{name}"), value))
            .collect(),
        Value::Array(list) => list
            .first()
            .map(|first| (format!("{path}[]"), first))
            .into_iter()
            .collect(),
        _ => Vec::new(),
    };
    if inner.is_empty() {
        found.push(path.to_owned());
    }
    for (path, value) in inner {
        fields_of(value, &path, found);
    }
}

/// The next version reads what this one leaves. When this fails, raise `HANDOVER_NUMBER` of the terminal host, and write the
/// new number and the new fields into `handed_over.json`. Agents then end and are resumed at that one update.
#[test]
fn what_is_left_of_a_session_changes_only_with_the_number() {
    play(|world| async move {
        let left = leave(working(&world).await);
        let mut fields = Vec::new();
        fields_of(&serde_json::to_value(&left).unwrap(), "", &mut fields);
        fields.sort();
        let now = json!({ "number": HANDOVER_NUMBER, "fields": fields });
        let known: Value = serde_json::from_str(include_str!("handed_over.json")).unwrap();
        assert_eq!(
            known,
            now,
            "{}",
            serde_json::to_string_pretty(&now).unwrap()
        );
    });
}

const OTHER_TASK: &str = "00000002-0000-0000-0000-000000000000";

/// The terminals that the host was told to end since the log was read last, and whether it was told to end itself.
fn ended(world: &World) -> (Vec<u64>, bool) {
    let told = world.fake.log.take();
    let kills = |entry: &&Value| entry[1] == "post" && entry[2]["type"] == "kill";
    let kills = told.iter().filter(kills);
    let kills = kills.map(|entry| entry[2]["ptyId"].as_u64().unwrap());
    (
        kills.collect(),
        told.iter().any(|entry| entry[1] == "shutdown"),
    )
}

/// One agent at work, and one that has printed nothing yet.
async fn working_and_starting(world: &World) -> App {
    let app = working(world).await;
    let mut start = start_of(world, "session-two");
    start.input.task_id = OTHER_TASK.to_owned();
    assert!(app.manager.spawn(start).await.is_ok());
    app.manager.set_agents_can_stay(|| true);
    world.fake.log.take();
    app
}

#[test]
fn an_update_ends_only_the_agents_that_cannot_work_on() {
    play(|world| async move {
        let app = working_and_starting(&world).await;
        assert!(app.manager.works_on_through_an_update(ONE));
        assert!(!app.manager.works_on_through_an_update("session-two"));
        assert!(app.manager.begin_leaving().await);
        // Until here both are listed, because their rows are written from the list.
        assert_eq!(app.manager.list_sessions().len(), 2);
        let left = app.manager.leaving_agents();
        assert_eq!(left.sessions.len(), 1);
        assert_eq!(left.sessions[0].terminal.session_id, ONE);
        assert_eq!(left.ends.len(), 1);

        app.manager.kill_all(true);
        app.manager.dispose();
        world.fake.advance_on_local_set(10_000).await;
        let (kills, host_ends) = ended(&world);
        assert_eq!(kills.len(), 1);
        assert_ne!(kills[0], left.ends[0].pty_id);
        assert!(!host_ends, "the host waits for the next app");
        assert!(app.exits().is_empty());
    });
}

#[test]
fn every_agent_ends_when_the_host_does_not_outlive_the_app() {
    play(|world| async move {
        let app = working_and_starting(&world).await;
        app.manager.set_agents_can_stay(|| false);
        assert!(!app.manager.begin_leaving().await);
        app.manager.kill_all(true);
        app.manager.dispose();
        world.fake.advance_on_local_set(10_000).await;
        let (kills, host_ends) = ended(&world);
        assert_eq!(kills.len(), 2);
        assert!(host_ends);
    });
}

#[test]
fn every_agent_ends_when_the_host_does_not_answer() {
    play(|world| async move {
        let app = working_and_starting(&world).await;
        let fails = serde_json::from_value(json!([{ "fails": "timeout" }])).unwrap();
        world.host.set_answers("beginHandover", fails);
        assert!(!app.manager.begin_leaving().await);
        assert!(app.manager.leaving_agents().sessions.is_empty());
        app.manager.kill_all(true);
        app.manager.dispose();
        world.fake.advance_on_local_set(10_000).await;
        let (kills, host_ends) = ended(&world);
        assert_eq!(kills.len(), 2);
        assert!(host_ends);
    });
}

#[test]
fn agents_that_the_host_does_not_keep_end_before_it() {
    play(|world| async move {
        let app = working_and_starting(&world).await;
        assert!(app.manager.begin_leaving().await);
        let pty_id = app.manager.leaving_agents().ends[0].pty_id;
        app.manager.kill_all(true);
        app.manager.dispose();
        world.fake.advance_on_local_set(10_000).await;
        assert!(!ended(&world).0.contains(&pty_id));

        let ending = app.manager.end_leaving();
        rest().await;
        assert!(!ended(&world).1, "the host went before the agent");
        world.fake.advance_on_local_set(10_000).await;
        ending.await;
        let (kills, host_ends) = ended(&world);
        assert_eq!(kills, [pty_id]);
        assert!(host_ends);
    });
}
