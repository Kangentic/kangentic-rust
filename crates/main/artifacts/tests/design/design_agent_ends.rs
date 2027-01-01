//! What a Design agent's start and end do when something changes under them, or fails.

use std::slice::from_ref;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use futures_util::FutureExt as _;
use kangentic_agent_common::agent::cli::cli_target::CliTarget;
use kangentic_agent_common::files::Files as _;
use kangentic_artifacts::artifacts::design_agent::DesignAgentStarter;
use kangentic_shared_types::ActivityState;
use serde_json::json;

use super::artifact_app::PROJECT;
use super::design_agent_app::{Rig, SESSIONS, gate, settle, until};
use super::design_agent_facts::wsl;
use super::lines::Lines;

const MISSING: &str = "No conversation found with session ID: conversation-1";

/// Opens the view of a new task, and waits for its agent.
async fn viewed(rig: &Rig) -> (String, String) {
    let task = rig.databases.add_task();
    rig.agents.warm(PROJECT, &task).unwrap();
    until(|| rig.agents.is_up(&task)).await;
    let session = rig.agents.live_session(&task).unwrap();
    (task, session)
}

async fn breaks() {
    panic!("the wait broke off");
}

#[tokio::test]
async fn says_why_the_new_conversation_did_not_start_either() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    rig.keep(&task, json!({}));
    *rig.sessions.scrollback.lock().unwrap() = Some(MISSING.to_owned());
    // The terminals are gone by the time the second one is wanted.
    let sessions = Arc::downgrade(&rig.sessions);
    let takes_terminals = move |_: &str| {
        if let Some(sessions) = sessions.upgrade() {
            *sessions.spawn_error.lock().unwrap() = Some("no terminal");
        }
    };
    *rig.sessions.on_kill.lock().unwrap() = Some(Arc::new(takes_terminals));
    let error = rig.start(&task).await.unwrap_err();
    assert_eq!(error.to_string(), "no terminal");
    assert_eq!(rig.spawned().len(), 1);
    assert_eq!(rig.kept(&task), None);
}

#[tokio::test]
async fn keeps_the_conversation_when_the_output_of_the_agent_cannot_be_read() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    rig.keep(&task, json!({}));
    *rig.sessions.scrollback.lock().unwrap() = None;
    let error = rig.start(&task).await.unwrap_err();
    assert_eq!(error.to_string(), "output gone");
    assert_eq!(rig.killed(), rig.spawned_ids());
    assert_eq!(rig.spawned().len(), 1);
    assert!(rig.kept(&task).is_some());
}

#[tokio::test]
async fn reports_a_conversation_that_a_distro_no_longer_has_as_one_of_wsl() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    *rig.places.cli_target.lock().unwrap() = Some(CliTarget::new(wsl("Ubuntu"), "claude"));
    let kept = r#"{"kind":"wsl","distro":"Ubuntu"}"#;
    rig.keep(&task, json!({ "cliTarget": kept }));
    *rig.sessions.scrollback.lock().unwrap() = Some(MISSING.to_owned());
    rig.start(&task).await.unwrap();
    let tags = json!({ "agent": "claude", "resume_cause": "no_conversation", "cli_place": "wsl" });
    assert_eq!(rig.reports.take_messages()[0][1], tags);
}

#[tokio::test]
async fn a_message_that_looked_while_another_started_the_new_agent_gets_that_one() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    let first = rig.start(&task).await.unwrap();
    rig.sessions.calls.lock().unwrap().clear();
    let (looked, waits) = gate::<bool>();
    rig.sessions.agent_left.once(waits);
    let early = rig.begin(&task);
    until(|| !rig.sessions.called("agent_left").is_empty()).await;
    let left = first.clone();
    rig.sessions
        .agent_left
        .always(move |_, session| session == left);
    let (ready, waits) = gate::<bool>();
    rig.sessions.input_ready.once(waits);
    let late = rig.begin(&task);
    until(|| rig.spawned().len() == 2).await;
    looked.send(true).unwrap();
    settle().await;
    ready.send(true).unwrap();
    let new = late.await.unwrap().unwrap();
    assert_eq!(early.await.unwrap().unwrap(), new);
    assert_eq!(rig.spawned_ids(), [first, new]);
}

#[tokio::test]
async fn a_view_starts_nothing_for_a_task_or_a_project_that_is_gone() {
    let rig = Rig::new();
    rig.agents.warm(PROJECT, "no-task").unwrap();
    assert!(!rig.agents.is_starting("no-task"));
    let task = rig.databases.add_task();
    // It is there as the choice is read, and gone as the start is prepared.
    *rig.projects.answers_left.lock().unwrap() = Some(1);
    rig.agents.warm(PROJECT, &task).unwrap();
    assert!(!rig.agents.is_starting(&task));
}

#[tokio::test]
async fn keeps_an_unused_agent_while_the_choice_cannot_be_read() {
    let lines = Lines::default();
    let _logged = lines.listen();
    let rig = Rig::new();
    viewed(&rig).await;
    rig.projects.is_broken.store(true, Ordering::Relaxed);
    assert!(rig.agents.end_closed());
    assert!(rig.agents.end_closed());
    assert!(rig.killed().is_empty());
    assert_eq!(lines.take("Could not read which Design agent").len(), 2);
}

#[tokio::test]
async fn a_message_that_comes_during_the_second_check_keeps_the_agent() {
    let rig = Rig::new();
    let (task, session) = viewed(&rig).await;
    rig.agents.end_closed();
    let agents = Arc::downgrade(&rig.agents);
    let sends = move |_: &str| {
        if let Some(agents) = agents.upgrade() {
            let message = agents.session_for(PROJECT, &task, DesignAgentStarter::Send);
            // It has its agent at once.
            assert!(message.now_or_never().is_some());
        }
    };
    *rig.sessions.on_is_open.lock().unwrap() = Some(Arc::new(sends));
    rig.agents.end_closed();
    assert!(rig.killed().is_empty());
    assert!(rig.sessions.rows.lock().unwrap().contains_key(&session));
}

#[tokio::test]
async fn an_unused_agent_that_something_else_ends_during_the_check_is_ended_once() {
    let lines = Lines::default();
    let _logged = lines.listen();
    let rig = Rig::new();
    let (_task, session) = viewed(&rig).await;
    rig.agents.end_closed();
    let (agents, asks) = (Arc::downgrade(&rig.agents), AtomicBool::new(true));
    let ends = move |session: &str| {
        if let Some(agents) = agents
            .upgrade()
            .filter(|_| asks.swap(false, Ordering::Relaxed))
        {
            drop(agents.end_session(session));
        }
    };
    *rig.sessions.on_is_open.lock().unwrap() = Some(Arc::new(ends));
    rig.agents.end_closed();
    assert_eq!(rig.killed(), from_ref(&session));
    assert_eq!(rig.sessions.called("remove"), [session]);
    assert!(lines.take("ended unused").is_empty());
}

#[tokio::test]
async fn an_end_that_breaks_off_is_told_and_one_nobody_waits_for_is_reported() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    let session = rig.start(&task).await.unwrap();
    rig.sessions.exits.once(breaks());
    let error = rig.agents.end_session(&session).await.unwrap_err();
    assert_eq!(error.to_string(), "The end of a Design agent broke off");
    assert!(rig.reports.stages().is_empty());

    let task = rig.databases.add_task();
    let session = rig.start(&task).await.unwrap();
    let idle = ActivityState::Idle;
    rig.sessions
        .activities
        .lock()
        .unwrap()
        .insert(session.clone(), idle);
    rig.sessions.exits.once(breaks());
    rig.agents.idle_timeout(&session);
    until(|| !rig.reports.stages().is_empty()).await;
    assert_eq!(rig.reports.stages(), ["idle_end"]);
}

#[tokio::test]
async fn an_end_leaves_the_folder_of_a_project_that_is_gone() {
    let rig = Rig::new();
    let task = rig.databases.add_task();
    let session = rig.start(&task).await.unwrap();
    let folder = format!("{SESSIONS}/{session}");
    rig.sessions
        .change(&session, |session| session.project_id = "gone".to_owned());
    rig.agents.end_session(&session).await.unwrap();
    assert!(rig.files.exists(&folder));
    assert_eq!(rig.sessions.called("remove"), [session]);
}
