//! What the phone link asks of the sessions reaches the real session manager, for the session it names. The
//! terminal host starts nothing.

use std::rc::Rc;

use kangentic_pty_host::protocol::SeedFrame;
use kangentic_pty_lifecycle::agent_parser::AgentParser;
use kangentic_pty_lifecycle::session_row::Grid;
use kangentic_pty_sessions::agent::SessionAgent;
use kangentic_pty_sessions::manager::{MobileTerminals, RESTING_GRID_DELAY, StartInput};
use kangentic_quiet_sessions::{QuietSessions, play, settle};
use kangentic_shared_types::{PtyResizeOrigin, SessionStatus};
use serde_json::{Value, json};

use crate::phone_sessions::PhoneSessions;

/// The phone shows every terminal and chose no size.
struct Watching;

impl MobileTerminals for Watching {
    fn is_size_held(&self, _: &str) -> bool {
        false
    }

    fn has_stream_subscriber(&self, _: &str) -> bool {
        true
    }
}

/// An agent that says when it has started.
struct SaysWhenStarted;

impl AgentParser for SaysWhenStarted {
    fn reports_agent_start(&self) -> bool {
        true
    }
}

impl SessionAgent for SaysWhenStarted {}

/// Two shells of two projects run. The first one's agent asks for permission to run a call.
async fn world() -> QuietSessions {
    let quiet = QuietSessions::new().await.unwrap();
    for number in ["1", "2"] {
        let input = quiet
            .input(
                &format!("s-{number}"),
                &format!("task-{number}"),
                &format!("project-{number}"),
            )
            .unwrap();
        quiet.start(input).await.unwrap();
    }
    let events = [
        json!({ "ts": 1, "type": "tool_start", "tool": "Bash", "toolId": "call" }),
        json!({ "ts": 2, "type": "idle", "detail": "permission" }),
    ];
    let events = events.map(|event| serde_json::from_value(event).unwrap());
    quiet
        .manager
        .telemetry()
        .ingest_events("s-1", events.into(), false);
    settle().await;
    let _ = quiet.take_asked();
    quiet
}

/// Whether the host was told or asked something with this value of this session or terminal.
fn told(asked: &[Value], needle: &str) -> bool {
    asked.iter().any(|entry| entry.to_string().contains(needle))
}

#[test]
fn a_phone_reads_the_session_it_names() {
    play(async {
        let quiet = world().await;
        let phone = &*quiet.manager;

        let mut listed: Vec<String> = PhoneSessions::list(phone)
            .into_iter()
            .map(|session| session.id)
            .collect();
        listed.sort();
        assert_eq!(listed, ["s-1", "s-2"]);
        let second = PhoneSessions::session(phone, "s-2").unwrap();
        assert_eq!(second.task_id, "task-2");
        assert!(PhoneSessions::session(phone, "none").is_none());

        let activities = PhoneSessions::activities(phone);
        assert!(activities.contains_key("s-1"));
        assert_eq!(activities, quiet.manager.activity_cache());
        let reason = PhoneSessions::activity_reason(phone, "s-1");
        assert!(reason.is_some());
        assert!(reason == quiet.manager.activity_reason("s-1"));

        let snapshot = PhoneSessions::activity_snapshot(phone, "s-1").unwrap();
        assert!(snapshot.permission_pending);
        assert!(snapshot.activity == activities["s-1"]);
        let held = quiet.manager.telemetry().activity_stats_snapshot("s-1");
        let prompt = PhoneSessions::open_prompt(phone, "s-1").unwrap();
        assert_eq!(prompt.awaited_tool_id.as_deref(), Some("call"));
        assert!(held.unwrap().permission_pending);
        assert!(PhoneSessions::open_prompt(phone, "s-2").is_none());
        let call = PhoneSessions::open_tool_call(phone, "s-1", "call").unwrap();
        assert_eq!(call.id.as_deref(), Some("call"));
        assert!(PhoneSessions::open_tool_call(phone, "s-1", "another").is_none());
        assert!(PhoneSessions::open_tool_call(phone, "s-2", "call").is_none());

        let usage = json!({ "cost": { "totalCostUsd": 7, "totalDurationMs": 70 } });
        quiet
            .manager
            .telemetry()
            .set_session_usage("s-2", serde_json::from_value(usage).unwrap());
        let usage = PhoneSessions::usage(phone, "s-2").unwrap();
        assert_eq!(usage.cost.total_cost_usd, 7.0);
        assert!(PhoneSessions::usage(phone, "none").is_none());

        assert!(PhoneSessions::is_writable(phone, "s-1"));
        assert!(!PhoneSessions::is_writable(phone, "none"));
        assert!(!PhoneSessions::is_ending(phone, "s-1"));
        assert!(PhoneSessions::is_ending(phone, "none"));
    })
    .unwrap();
}

// runs-here: the terminal host is a fake, so no process starts or ends.
#[test]
fn what_a_phone_types_and_sizes_reaches_that_terminal() {
    play(async {
        let quiet = world().await;
        let phone = &*quiet.manager;
        let first = quiet.terminal_of("s-1").unwrap();
        let pty = |entry: &Value| entry["ptyId"] == first;

        assert!(PhoneSessions::last_user_input_at(phone, "s-1").is_none());
        PhoneSessions::write(phone, "s-1", "typed by the phone");
        settle().await;
        let asked = quiet.take_asked();
        assert!(
            asked
                .iter()
                .any(|entry| pty(entry) && told(std::slice::from_ref(entry), "typed by the phone"))
        );
        let typed = json!({ "type": "userInput", "sessionId": "s-1", "at": 5 });
        assert!(quiet.host.tell(typed));
        settle().await;
        assert_eq!(PhoneSessions::last_user_input_at(phone, "s-1"), Some(5.0));
        assert!(PhoneSessions::last_user_input_at(phone, "s-2").is_none());

        let desktop = Grid {
            cols: 123,
            rows: 31,
        };
        assert!(PhoneSessions::resize(
            phone,
            "s-1",
            desktop,
            PtyResizeOrigin::Desktop
        ));
        assert!(!PhoneSessions::resize(
            phone,
            "s-1",
            desktop,
            PtyResizeOrigin::Desktop
        ));
        let small = Grid { cols: 40, rows: 20 };
        assert!(PhoneSessions::resize(
            phone,
            "s-1",
            small,
            PtyResizeOrigin::Mobile
        ));
        let now = PhoneSessions::size(phone, "s-1").unwrap();
        assert_eq!((now.cols, now.rows), (40, 20));
        let kept = PhoneSessions::desktop_size(phone, "s-1").unwrap();
        assert_eq!((kept.cols, kept.rows), (123, 31));

        // A terminal nobody on the desktop shows gets the resting size when a phone takes it, and after it lets go.
        PhoneSessions::set_mobile_terminals(phone, Rc::new(Watching));
        PhoneSessions::park_size(phone, "s-1");
        let parked = PhoneSessions::size(phone, "s-1").unwrap();
        assert_eq!((parked.cols, parked.rows), (210, 48));
        PhoneSessions::resize(phone, "s-2", small, PtyResizeOrigin::Mobile);
        PhoneSessions::reconsider_size(phone, "s-2");
        let delay = u64::try_from(RESTING_GRID_DELAY.as_millis()).unwrap();
        quiet.advance(delay).await;
        let parked = PhoneSessions::size(phone, "s-2").unwrap();
        assert_eq!((parked.cols, parked.rows), (210, 48));
    })
    .unwrap();
}

#[test]
fn a_phone_gets_the_screen_and_the_output_of_the_named_session() {
    play(async {
        let quiet = world().await;
        let phone = &*quiet.manager;
        quiet.host.answer("getSerializedFrame", json!("the screen"));
        quiet.host.answer(
            "getSeedFrame",
            json!({ "frame": "seed", "barrierOffset": 5, "settleMs": 0, "serializeMs": 0 }),
        );

        let screen = quiet.finish(PhoneSessions::screen(phone, "s-2")).await;
        assert_eq!(screen.unwrap(), "the screen");
        assert!(told(&quiet.take_asked(), "s-2"));
        let seeded = quiet
            .finish(PhoneSessions::seed_frame(phone, "s-1", Some(3)))
            .await;
        let SeedFrame { frame, .. } = seeded.unwrap();
        assert_eq!(frame, "seed");
        let asked = quiet.take_asked();
        assert!(told(&asked, "s-1") && !told(&asked, "s-2"));
        assert!(told(&asked, "\"scrollbackLines\":3"));

        let tapped = PhoneSessions::tap_output(phone, "s-2");
        settle().await;
        assert!(told(&quiet.take_asked(), r#""sessionIds":["s-2"]"#));
        drop(tapped);
        settle().await;
        assert!(told(&quiet.take_asked(), r#""sessionIds":[]"#));
    })
    .unwrap();
}

// runs-here: the terminal host is a fake, so no process starts or ends.
#[test]
fn a_sessions_agent_its_install_and_the_file_it_reported_are_known() {
    play(async {
        let quiet = world().await;
        let phone = &*quiet.manager;
        let target = json!({
            "kind": "wsl", "distro": "Ubuntu", "homeLinux": "/home/dev",
            "homeUnc": r"\\wsl.localhost\Ubuntu\home\dev", "uncRoot": r"\\wsl.localhost\Ubuntu",
        });
        let input = quiet.input("s-5", "task-5", "project-1").unwrap();
        let mut input = serde_json::to_value(input).unwrap();
        input["agentName"] = json!("near");
        input["cliTarget"] = target.clone();
        quiet
            .start(serde_json::from_value(input).unwrap())
            .await
            .unwrap();
        assert_eq!(
            PhoneSessions::agent_name(phone, "s-5").as_deref(),
            Some("near")
        );
        assert_eq!(json!(PhoneSessions::cli_target(phone, "s-5")), target);
        assert!(PhoneSessions::agent_name(phone, "none").is_none());
        assert!(PhoneSessions::cli_target(phone, "s-2").is_none());

        let usage = json!({ "transcriptPath": "/reported.jsonl" });
        quiet
            .manager
            .telemetry()
            .set_session_usage("s-2", serde_json::from_value(usage).unwrap());
        assert_eq!(
            PhoneSessions::transcript_path(phone, "s-2").as_deref(),
            Some("/reported.jsonl")
        );
        assert!(PhoneSessions::transcript_path(phone, "s-1").is_none());
    })
    .unwrap();
}

// runs-here: the terminal host is a fake, so no process starts or ends.
#[test]
fn a_phone_ends_a_command_terminal_and_sees_an_agent_that_still_starts() {
    play(async {
        let quiet = world().await;
        let phone = &*quiet.manager;

        let input = quiet.input("s-3", "task-3", "project-1").unwrap();
        let start = StartInput {
            agent: Some(Rc::new(SaysWhenStarted)),
            ..input.into()
        };
        quiet.finish(quiet.manager.spawn(start)).await.unwrap();
        assert!(PhoneSessions::is_agent_starting(phone, "s-3"));
        assert!(!PhoneSessions::is_agent_starting(phone, "s-1"));

        let input = quiet.input("s-4", "task-4", "project-1").unwrap();
        let mut input = serde_json::to_value(input).unwrap();
        input["transient"] = json!(true);
        quiet
            .start(serde_json::from_value(input).unwrap())
            .await
            .unwrap();
        PhoneSessions::end_command_terminal(phone, "s-4");
        PhoneSessions::end_command_terminal(phone, "s-1");
        quiet.advance(5_000).await;
        assert!(PhoneSessions::session(phone, "s-4").is_none());
        let task = PhoneSessions::session(phone, "s-1").unwrap();
        assert_eq!(task.status, SessionStatus::Running);
    })
    .unwrap();
}
