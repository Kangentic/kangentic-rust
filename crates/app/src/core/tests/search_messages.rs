//! The messages about the search and the Knowledge Graph, asked of the running core over real databases and files. What
//! is expected is what the handlers of `search.ts` do.

use kangentic_artifact_viewer::bridge::messages::{knowledge_graph, search};
use kangentic_shared_types::SearchHit;

use super::git_messages::fill_repository;
use super::tool_server_asked::Agent;
use super::*;

impl Desktop {
    pub async fn project_id(&self) -> String {
        let current = self
            .send::<project_messages::GetCurrent>(json!({}))
            .await
            .unwrap();
        current.unwrap().id
    }

    async fn found(&self, query: &str) -> Vec<Value> {
        let input =
            json!({ "query": query, "scope": "all", "currentProjectId": self.project_id().await });
        let hits: Vec<SearchHit> = self
            .send::<search::Everything>(json!({ "input": input }))
            .await
            .unwrap();
        hits.iter()
            .map(|hit| serde_json::to_value(hit).unwrap())
            .collect()
    }

    /// Asks again until the index has read what is new.
    async fn found_later(&self, query: &str, kind: &str) -> Value {
        let found = async {
            loop {
                let mut hits = self.found(query).await.into_iter();
                if let Some(hit) = hits.find(|hit| hit["kind"] == kind) {
                    break hit;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(60), found)
            .await
            .unwrap()
    }

    /// A session that ended, with what its hooks and its agent wrote.
    pub async fn past_session(&self, task: &Task) {
        let folder = Path::new(&self.project_path().await)
            .join(".kangentic")
            .join("sessions")
            .join("s");
        std::fs::create_dir_all(&folder).unwrap();
        let event = json!({ "ts": 1_767_225_600_000_u64, "type": "tool_start", "tool": "Bash", "detail": "make marmalade" });
        std::fs::write(folder.join("events.jsonl"), format!("{event}\n")).unwrap();

        // The home folder of the core's agents, which is not the owner's.
        let written = self
            .guard
            .data_dir()
            .join("home")
            .join(".claude")
            .join("projects")
            .join("w");
        std::fs::create_dir_all(&written).unwrap();
        let conversation = written.join("c.jsonl");
        let line = |kind: &str, content: Value| {
            json!({ "type": kind, "uuid": kind, "sessionId": "c", "timestamp": "2026-01-01T00:00:00.000Z",
                "message": { "role": kind, "content": content } })
        };
        let said = [
            line("user", json!("Where does the quince go?")),
            line(
                "assistant",
                json!([{ "type": "text", "text": "The quince goes into the blue jar." }]),
            ),
        ];
        std::fs::write(&conversation, said.map(|line| format!("{line}\n")).concat()).unwrap();
        let (task_id, conversation) = (task.id.clone(), conversation.display().to_string());
        let insert = move |desk: &Desk| {
            let project = desk.project(None)?;
            let sql = "INSERT INTO sessions (id, task_id, session_type, agent_session_id, command, cwd, status,
                         started_at, transcript_path)
                       VALUES ('s', ?, 'claude_agent', 'c', 'c', '/w', 'exited', '2026-01-01T00:00:00.000Z', ?)";
            project
                .database()
                .execute(sql, [&task_id, &conversation])
                .unwrap();
            Ok(())
        };
        self.desk.ask(insert).await.unwrap();
    }
}

// runs-here: the only process is git, in a temp folder
#[tokio::test]
async fn a_search_finds_tasks_events_and_conversations() {
    let desktop = start();
    fill_repository(Path::new(&desktop.project_path().await));
    let task = desktop.create("Boil the Marmalade", "To Do").await;
    desktop.past_session(&task).await;

    let hits = desktop.found("marmalade").await;
    let kinds: Vec<&str> = hits
        .iter()
        .map(|hit| hit["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["task", "session_event"]);
    assert_eq!(hits[0]["taskId"], json!(task.id));
    assert_eq!(hits[1]["taskTitle"], "Boil the Marmalade");
    let hits = desktop.found("test proj").await;
    assert_eq!(hits[0]["kind"], "project");

    // What agents said is in the index, which reads everything again.
    desktop
        .send::<knowledge_graph::RebuildIndex>(json!({}))
        .await
        .unwrap();
    let hit = desktop.found_later("quince", "conversation").await;
    assert_eq!(hit["taskId"], json!(task.id));
    assert_eq!(hit["agentName"], "Claude Code");

    let status = desktop
        .send::<knowledge_graph::GetStatus>(json!({}))
        .await
        .unwrap();
    let status = serde_json::to_value(status).unwrap();
    assert_eq!(status["indexingEnabled"], true, "{status}");
    let graphs = desktop
        .send::<knowledge_graph::GraphProjects>(json!({}))
        .await
        .unwrap();
    let graphs = serde_json::to_value(graphs).unwrap();
    assert_eq!(
        graphs[0]["id"],
        json!(desktop.project_id().await),
        "{graphs}"
    );

    // The worker lets go of the databases before the core ends.
    desktop.desk.finish().await;
    assert_eq!(open_databases(&desktop.guard), Vec::<String>::new());
}

// runs-here: it listens on 127.0.0.1 alone, and the only process is git, in a temp folder
#[tokio::test]
async fn a_project_of_a_removed_host_is_gone_from_the_search_and_for_agents() {
    let desktop = start();
    let agent = Agent::of(&desktop).await;
    desktop.made("Orchard").await;
    let kinds = |hits: Vec<Value>| -> Vec<Value> {
        let kinds = hits.into_iter().map(|mut hit| hit["kind"].take());
        kinds.collect()
    };
    assert_eq!(kinds(desktop.found("orchard").await), ["project"]);
    let listed = agent.does("kangentic_list_projects", json!({})).await;
    assert!(listed.contains("Orchard"), "{listed}");

    let remove_its_host = |desk: &Desk| {
        let global = desk.databases.global()?;
        let sql = "INSERT INTO ssh_hosts (id, name, destination, created_at, removed_at)
                   VALUES ('h', 'Box', 'dev@box', 't', 't');
                   UPDATE projects SET remote_host_id = 'h', remote_path = '/srv/work' WHERE name = 'Orchard';";
        global.execute_batch(sql).unwrap();
        Ok(())
    };
    desktop.desk.ask(remove_its_host).await.unwrap();
    assert_eq!(kinds(desktop.found("orchard").await), [""; 0]);
    let listed = agent.does("kangentic_list_projects", json!({})).await;
    assert!(!listed.contains("Orchard"), "{listed}");
}

#[tokio::test]
async fn a_question_says_that_no_agent_is_chosen() {
    let desktop = start();
    let asked = json!({ "question": "What is new?", "projectId": desktop.project_id().await,
        "granularity": null, "requestId": "r", "context": null });
    let answer = desktop
        .send::<knowledge_graph::AnswerFromGraph>(asked)
        .await
        .unwrap();
    let answer = serde_json::to_value(answer).unwrap();
    assert_eq!(answer["setup"], "agent", "{answer}");
}
