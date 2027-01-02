//! What the commands behind the tools ask the registry.

use std::rc::Rc;
use std::sync::Arc;

use kangentic_accounts::moves::task_switch::{SwitchRefusal, TaskAccountSwitchResult};
use kangentic_agent_commands::app::{Accounts, AgentHistories, StoredConversation};
use kangentic_agent_common::agent::cli::cli_target::place_of_record;
use kangentic_agent_core::adapter::Feature;
use kangentic_agent_core::project_context::{AppAccounts, AppAgents, LiveAgents};
use kangentic_agent_core::registry::AgentRegistry;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_artifacts::artifacts::outside::Agents;
use kangentic_port_fixtures::load;
use kangentic_retrieval_index::remote_targets::{
    RemoteExecutionAgents, adopt_remote_targets, collect_remote_targets,
};
use kangentic_shared_types::{ResolvedExecutionTarget, StoredCliTarget};
use serde_json::{Value, json};

use super::computer::Computer;
use super::stand_in::{Cli, StandIn, held, plain_facts};
use super::transcripts::world::{World, agents};

/// Each answer against the members the original's adapter has, for every agent of the app.
#[test]
fn the_commands_hear_of_an_agent_what_the_original_declares() {
    let recording: Value =
        serde_json::from_str(include_str!("../../fixtures/adapter-members.json"))
            .expect("a recording");
    let app = AppAgents(Arc::new(Computer::new().agents));
    let mut seen = Vec::new();
    let cases = load(env!("CARGO_MANIFEST_DIR"), "adapter-members");
    for (index, case) in cases.iter().enumerate() {
        let name: String = case.argument(0);
        let Some(members) = recording["cases"][index]["output"].as_object() else {
            assert!(Agents::get(&app, &name).is_none(), "{name}");
            assert!(app.session_type(&name).is_none(), "{name}");
            continue;
        };
        let member = |member: &str| members.get(member).cloned().unwrap_or_default();
        let has = |name: &str| ![Value::Null, json!(false)].contains(&member(name));
        let agent = Agents::get(&app, &name).expect("an agent");
        let session_type = agent.session_type();
        assert_eq!(app.session_type(&name).as_ref(), Some(&session_type));
        let history = app.agent(&session_type).expect("an agent");
        let answers = json!([
            session_type,
            agent.remote_cli_name(),
            agent.publishes_artifacts(),
            agent.reads_transcripts(),
            history.name,
            history.display_name,
            history.reads_transcripts,
        ]);
        let declared = json!([
            member("sessionType"),
            member("remoteCliName"),
            has("artifactPublishing"),
            has("parseTranscript") || has("parseTranscriptWindow"),
            member("name"),
            member("displayName"),
            has("parseTranscript"),
        ]);
        assert_eq!(answers, declared, "{name}");
        seen.push(name);
    }
    seen.sort();
    let mut names = Agents::names(&app);
    names.sort();
    assert_eq!(seen, names);
    assert!(app.agent("no_such_agent").is_none());
}

#[tokio::test]
async fn an_agent_is_looked_for_where_the_settings_say() {
    let agent = StandIn::new(plain_facts("one"), Some(Cli::default()), &Arc::default());
    let mut registry = AgentRegistry::default();
    registry.register(agent.clone());
    let app = AppAgents(Arc::new(registry));
    let asked = Agents::get(&app, "one").expect("an agent");

    assert!(
        asked
            .is_installed(Some("/my/one"))
            .await
            .expect("an answer")
    );
    held(&agent.now).cli = None;
    assert!(!asked.is_installed(None).await.expect("an answer"));
    // An answer an earlier launch kept does not do: the program may be gone since.
    let detections = held(&agent.heard).detections.clone();
    assert_eq!(
        detections,
        [(Some("/my/one".to_owned()), false), (None, false)]
    );

    held(&agent.now).detection_fails = Some(Caught::named("Error", "spawn EACCES"));
    let error = asked.is_installed(None).await.expect_err("a failure");
    assert_eq!(error.to_string(), "spawn EACCES");
}

/// Only the agents with servers of their own say and hear where their sessions run.
#[test]
fn the_servers_agents_know_go_to_another_copy_and_back() {
    let target: ResolvedExecutionTarget = serde_json::from_value(json!({
        "url": "http://127.0.0.1:4096", "auth": { "type": "none" }, "workingDirectory": "/srv/app"
    }))
    .expect("a target");
    let computers = [Computer::new(), Computer::new()];
    let [main, worker] = computers.map(|computer| AppAgents(Arc::new(computer.agents)));
    assert_eq!(collect_remote_targets(&main), []);

    let with_servers = main
        .0
        .adapters()
        .filter(|agent| agent.has(Feature::RemoteExecution));
    let with_servers: Vec<&str> = with_servers.map(|agent| agent.name()).collect();
    assert!(!with_servers.is_empty());
    for name in Agents::names(&main) {
        let known = vec![(format!("/work/{name}"), target.clone())];
        main.adopt_targets(&name, known);
    }
    let sent = collect_remote_targets(&main);
    let named: Vec<&str> = sent.iter().map(|entry| &*entry.adapter).collect();
    assert_eq!(named, with_servers);

    adopt_remote_targets(&worker, sent.clone());
    assert_eq!(collect_remote_targets(&worker), sent);
    adopt_remote_targets(&worker, Vec::new());
    assert_eq!(collect_remote_targets(&worker), []);
}

#[tokio::test]
async fn a_conversation_is_looked_for_with_all_that_is_known_of_it() {
    let world = World::new(0);
    world.files.put("one", "{}");
    let mut registry = AgentRegistry::default();
    for agent in agents(&world, None) {
        registry.register(agent);
    }
    let app = AppAgents(Arc::new(registry));
    let host = place_of_record(Some(r#"{"kind":"ssh","hostId":"h"}"#));
    assert!(host.is_some());
    let conversation = |id: &str, place, reported_path: Option<&str>| StoredConversation {
        agent_session_id: id.to_owned(),
        cwd: "/work/app".to_owned(),
        place,
        reported_path: reported_path.map(str::to_owned),
    };
    let known = conversation("one", None, None);
    let found = app.locate("whole_agent", &known).await.expect("an answer");
    assert_eq!(found.as_deref(), Some("/s/one.jsonl"));
    let gone = conversation("two", host, Some("/s/three.jsonl"));
    assert_eq!(
        app.locate("mute_agent", &gone).await.expect("an answer"),
        None
    );
    assert_eq!(
        app.locate("no_such_agent", &known)
            .await
            .expect("an answer"),
        None
    );
    let asked = held(&world.asked).clone();
    assert_eq!(
        asked,
        [
            json!(["locate", "one"]),
            json!(["locate", "two", "ssh", "/s/three.jsonl"])
        ]
    );
}

#[tokio::test]
async fn no_account_is_switched_before_the_app_has_a_switcher() {
    let accounts = AppAccounts(Rc::new(|| None));
    let answer = accounts.switch_task("task-1", "dev@example.com").await;
    assert_eq!(
        answer.expect("an answer"),
        TaskAccountSwitchResult::Refused {
            reason: SwitchRefusal::Unavailable,
            runnable: Vec::new(),
            current: None,
        }
    );
}

/// Without the files an agent on a host has no
/// hooks and no tools, and without the seed a resumed Copilot starts empty.
#[test]
fn an_agent_names_what_its_session_needs_on_a_host() {
    let agents = Computer::new().agents;
    let named: Vec<(&str, Vec<&str>)> = agents
        .adapters()
        .map(|agent| (agent.name(), agent.remote_session_files().to_vec()))
        .filter(|(_, files)| !files.is_empty())
        .collect();
    let copilot = vec![
        "copilot-config/hooks/kangentic.json",
        "copilot-config/settings.json",
        "copilot-config/config.json",
        "copilot-config/mcp-config.json",
        "copilot-mcp.json",
    ];
    for (name, files) in [
        ("copilot", copilot),
        ("droid", vec!["droid-settings.json"]),
        ("antigravity", vec!["antigravity-settings.json"]),
    ] {
        assert!(named.contains(&(name, files)), "{name}: {named:?}");
    }
    assert_eq!(named.len(), 3, "{named:?}");

    let folder = tempfile::tempdir().expect("a folder");
    let sessions = folder.path().join(".kangentic").join("sessions");
    let state = |record: &str| {
        let home = sessions.join(record).join("copilot-config");
        home.join("session-state").join("a-conversation")
    };
    std::fs::create_dir_all(state("earlier")).expect("a folder");
    let host: StoredCliTarget = serde_json::from_value(json!({
        "kind": "ssh", "hostId": "lab", "home": "/home/dev", "shellName": "bash", "localHome": "", "roots": [],
    }))
    .expect("a target");
    let now = sessions.join("now").display().to_string();
    let seeds: Vec<_> = agents
        .adapters()
        .filter_map(|agent| agent.remote_resume_seed("a-conversation", &host, &now))
        .map(|seed| (seed.source, seed.target))
        .collect();
    let path = |record: &str| state(record).display().to_string();
    assert_eq!(seeds, [(path("earlier"), path("now"))]);
}
