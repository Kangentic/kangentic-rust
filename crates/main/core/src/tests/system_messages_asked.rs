//! The messages about conversations, usage, settings, agents and shells, asked of the running core over real databases
//! and files. What is expected is what `transcripts.ts`, `usage-stats.ts` and `system.ts` do.

use kangentic_agent_common::files::Files as _;
use kangentic_artifact_viewer::bridge::messages::{
    agent, agents, app, handoffs, keybindings, sessions, shell, transcripts, usage,
};

use super::*;
use crate::startup::own_files::OwnFiles;

fn as_json(answer: impl serde::Serialize) -> Value {
    serde_json::to_value(answer).unwrap()
}

#[tokio::test]
async fn a_conversation_is_read_page_by_page() {
    let desktop = start();
    let task = desktop.create("Boil the Marmalade", "To Do").await;
    desktop.past_session(&task).await;

    let sessions = json!({ "taskId": task.id, "projectId": null });
    let sessions = as_json(
        desktop
            .send::<transcripts::ListSessions>(sessions)
            .await
            .unwrap(),
    );
    assert_eq!(sessions[0]["sessionId"], "s", "{sessions}");
    assert_eq!(sessions[0]["agentName"], "Claude Code");

    let whole = json!({ "input": { "sessionId": "s" } });
    let whole = as_json(desktop.send::<transcripts::Get>(whole).await.unwrap());
    assert_eq!(whole["taskTitle"], "Boil the Marmalade", "{whole}");
    assert_eq!(whole["source"], "live");
    assert!(whole["entries"].to_string().contains("blue jar"), "{whole}");

    let page = json!({ "input": { "conversationId": "c", "direction": "around", "position": 0 } });
    let page = as_json(desktop.send::<transcripts::Page>(page).await.unwrap());
    assert!(page.to_string().contains("blue jar"), "{page}");

    let turn = json!({ "input": { "sessionId": "s", "turnUuid": "assistant" } });
    let turn = as_json(desktop.send::<transcripts::Locate>(turn).await.unwrap());
    assert_eq!(turn["status"], "in_tail", "{turn}");
    let times = json!({ "input": { "conversationId": "c" } });
    let times = as_json(desktop.send::<transcripts::Timeline>(times).await.unwrap());
    assert_eq!(
        (&times["status"], &times["conversationId"]),
        (&json!("ok"), &json!("c")),
        "{times}"
    );

    let nobody = json!({ "input": { "sessionId": "nobody" } });
    let nobody = as_json(desktop.send::<transcripts::Get>(nobody).await.unwrap());
    assert_eq!(nobody["source"], "none", "{nobody}");
    desktop.desk.finish().await;
}

#[tokio::test]
async fn the_usage_page_counts_what_the_sessions_used() {
    let desktop = start();
    let insert = |desk: &Desk| {
        let sql = "INSERT INTO usage_history (id, session_record_id, recorded_at, session_started_at,
                     total_cost_usd, total_input_tokens, total_output_tokens, tool_call_count, agent)
                   VALUES ('u', 's', '2026-01-02T00:00:00.000Z', '2026-01-01T00:00:00.000Z', 1.5, 100, 20, 7, 'claude')";
        assert_eq!(desk.project(None)?.database().execute(sql, []).unwrap(), 1);
        Ok(())
    };
    desktop.desk.ask(insert).await.unwrap();
    let project = desktop.project_id().await;
    for scope in [
        json!({ "kind": "project", "projectId": project }),
        json!({ "kind": "all" }),
    ] {
        let asked = json!({ "scope": scope, "period": "all", "drill": null, "customWindow": null });
        let stats = as_json(
            desktop
                .send::<usage::GetDashboardStats>(asked)
                .await
                .unwrap(),
        );
        let kpis = &stats["kpis"];
        assert_eq!(kpis["totalCostUsd"], 1.5, "{stats}");
        assert_eq!(kpis["totalTokens"], 120);
        assert_eq!(
            (&kpis["sessionCount"], &kpis["toolCallCount"]),
            (&json!(1), &json!(7))
        );
        assert_eq!(stats["byAgent"][0]["agent"], "claude");
        assert!(
            stats["skippedProjects"]
                .as_array()
                .is_none_or(Vec::is_empty),
            "{stats}"
        );
    }
    desktop.desk.finish().await;
}

#[tokio::test]
async fn the_agents_are_listed_and_none_is_installed() {
    let desktop = start();
    let asked = json!({ "forceRefresh": false, "projectPath": null });
    let agents = desktop.send::<agents::List>(asked).await.unwrap();
    assert!(agents.iter().any(|agent| agent.name == "claude"));
    let found: Vec<_> = agents.iter().filter(|agent| agent.found).collect();
    assert!(found.is_empty(), "{found:?}");
}

#[tokio::test]
async fn the_commands_of_a_project_are_found() {
    let desktop = start();
    let project = desktop.project_path().await;
    let commands = Path::new(&project)
        .join(".claude")
        .join("commands")
        .join("jam");
    std::fs::create_dir_all(&commands).unwrap();
    let text = "---\ndescription: Boils it\nargument-hint: [fruit]\n---\n";
    std::fs::write(commands.join("boil.md"), text).unwrap();
    let asked = json!({ "cwd": project });
    let found = as_json(desktop.send::<agent::ListCommands>(asked).await.unwrap());
    let expected = json!([{ "name": "jam:boil", "displayName": "/jam:boil", "description": "Boils it",
        "argumentHint": "[fruit]", "source": "command" }]);
    assert_eq!(found, expected);
}

#[test]
fn a_part_that_looks_upwards_stays_in_the_cores_own_folder() {
    let folder = tempfile::tempdir().unwrap();
    let data = folder.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(folder.path().join("theirs.md"), "theirs").unwrap();
    std::fs::write(data.join("ours.md"), "ours").unwrap();
    let files = OwnFiles(RunGuard::new(&data).unwrap());
    let text_of = |path: std::path::PathBuf| files.read_text(&path.display().to_string());
    assert_eq!(text_of(data.join("ours.md")).unwrap(), "ours");
    assert!(text_of(folder.path().join("theirs.md")).is_err());
    assert!(text_of(data.join("..").join("theirs.md")).is_err());
    assert!(
        files
            .names_in(&folder.path().display().to_string())
            .is_err()
    );
    let ours = data.join("ours.md").display().to_string();
    assert!(files.write(&ours, b"new").is_err());
}

#[tokio::test]
async fn the_version_and_the_shells_are_told_and_nothing_is_opened() {
    let desktop = start();
    let version = desktop.send::<app::GetVersion>(json!({})).await.unwrap();
    assert_eq!(version, env!("CARGO_PKG_VERSION"));
    let shells = desktop
        .send::<shell::GetAvailable>(json!({}))
        .await
        .unwrap();
    assert!(!shells.is_empty());
    assert!(
        !desktop
            .send::<shell::GetDefault>(json!({}))
            .await
            .unwrap()
            .is_empty()
    );

    let project = desktop.project_path().await;
    let opened = desktop
        .send::<shell::OpenPath>(json!({ "dirPath": project }))
        .await
        .unwrap();
    assert!(!opened.is_empty(), "it says why it did not open");
    // The original answers nothing for a link that it never opens.
    let blocked = json!({ "url": "file:///etc/passwd" });
    desktop.send::<shell::OpenExternal>(blocked).await.unwrap();
    let link = json!({ "url": "https://example.com" });
    assert!(desktop.send::<shell::OpenExternal>(link).await.is_err());
}

// runs-here: the core refuses to start the command
#[tokio::test]
async fn a_command_of_the_user_does_not_start() {
    let desktop = start();
    let project = desktop.project_path().await;
    let asked = json!({ "command": "echo hello", "cwd": project });
    let started = desktop.send::<shell::Exec>(asked).await.unwrap();
    assert!(started.pid.is_none());
    let asked = json!({ "command": " ", "cwd": project });
    let refused = desktop.send::<shell::Exec>(asked).await.unwrap_err();
    assert_eq!(
        refused.message,
        "shell:exec requires a non-empty command string"
    );
}

#[tokio::test]
async fn the_handoffs_of_a_task_are_listed() {
    let desktop = start();
    let task = desktop.create("changes hands", "To Do").await;
    let id = task.id.clone();
    let insert = move |desk: &Desk| {
        let sql = "INSERT INTO handoffs (id, task_id, from_agent, to_agent, trigger, created_at)
                   VALUES ('h', ?1, 'claude', 'codex', 'column_transition', '2026-01-01T00:00:00.000Z')";
        assert_eq!(
            desk.project(None)?.database().execute(sql, [&id]).unwrap(),
            1
        );
        Ok(())
    };
    desktop.desk.ask(insert).await.unwrap();
    let asked = json!({ "taskId": task.id });
    let handoffs = as_json(desktop.send::<handoffs::List>(asked).await.unwrap());
    assert_eq!(handoffs[0]["to_agent"], "codex", "{handoffs}");
}

#[tokio::test]
async fn a_saved_setting_is_told_to_every_window() {
    let desktop = start();
    let save = async {
        let patch = json!({ "config": { "theme": "light" } });
        assert!(desktop.send::<config::Set>(patch).await.unwrap().persisted);
    };
    let is_change = |push: &SentPush| push.read::<config::OnChanged>().is_some();
    desktop.heard(save, is_change).await;
    // It is on the disk, where the next start reads it.
    let kept = std::fs::read_to_string(desktop.guard.data_dir().join("config.json")).unwrap();
    let kept: Value = serde_json::from_str(&kept).unwrap();
    assert_eq!(kept["theme"], "light");
}

#[tokio::test]
async fn no_key_is_taken_from_the_whole_computer() {
    let desktop = start();
    let asked = json!({ "combos": ["Ctrl+Shift+K"] });
    let keys = as_json(
        desktop
            .send::<keybindings::ProbeGlobal>(asked)
            .await
            .unwrap(),
    );
    assert_eq!(keys, json!({ "Ctrl+Shift+K": "unsupported" }));
}

#[tokio::test]
async fn a_finished_task_says_what_its_sessions_used() {
    let desktop = start();
    let task = desktop.create("Used something", "Planning").await;
    desktop.past_session(&task).await;
    let used =
        "UPDATE sessions SET total_cost_usd = 1.5, total_input_tokens = 100, status = 'exited',
        exited_at = '2026-01-02T00:00:00.000Z'";
    desktop.sql(used).await;
    desktop.move_to(&task, "Done", None).await;
    let all = as_json(
        desktop
            .send::<sessions::ListSummaries>(json!({}))
            .await
            .unwrap(),
    );
    let one = json!({ "taskId": task.id });
    let one = as_json(desktop.send::<sessions::GetSummary>(one).await.unwrap());
    assert_eq!(one["totalCostUsd"], 1.5, "{one}");
    assert_eq!(all[&task.id]["totalCostUsd"], 1.5, "{all}");
    let nobody = json!({ "taskId": "nobody" });
    let nobody = desktop.send::<sessions::GetSummary>(nobody).await.unwrap();
    assert_eq!(nobody, None);
}

#[tokio::test]
async fn a_setting_of_a_project_wins_and_a_new_default_reaches_the_projects() {
    let desktop = start();
    let own = json!({ "overrides": { "git": { "defaultBaseBranch": "trunk" } } });
    let saved = desktop
        .send::<config::SetProjectOverrides>(own)
        .await
        .unwrap();
    assert!(saved.persisted);
    let kept = as_json(
        desktop
            .send::<config::GetProjectOverrides>(json!({}))
            .await
            .unwrap(),
    );
    assert_eq!(kept["git"]["defaultBaseBranch"], "trunk", "{kept}");
    let project = json!({ "projectId": desktop.project_id().await });
    let whole = as_json(desktop.send::<config::Get>(project).await.unwrap());
    assert_eq!(whole["git"]["defaultBaseBranch"], "trunk");
    let everywhere = json!({ "partial": { "git": { "defaultBaseBranch": "develop" } } });
    let changed = desktop
        .send::<config::SyncDefaultToProjects>(everywhere)
        .await;
    assert_eq!(changed.unwrap(), Number::new(1.0));
    let kept = as_json(
        desktop
            .send::<config::GetProjectOverrides>(json!({}))
            .await
            .unwrap(),
    );
    assert_eq!(kept["git"]["defaultBaseBranch"], "develop", "{kept}");
}
