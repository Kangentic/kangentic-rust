//! The tools for developers in a running core: what a build with them has, and that every other build has none of it.

use super::tool_server_asked::Agent;
use super::*;

/// The start of the names of the tools that inspect a preview.
const TOOLS: &str = "kangentic_devtools_";

async fn tools_of_an_agent(desktop: &Desktop) -> Vec<String> {
    let agent = Agent::of(desktop).await;
    let listed = agent.asks("tools/list", json!({})).await;
    let tools = listed["tools"].as_array().unwrap();
    let names = tools
        .iter()
        .map(|tool| tool["name"].as_str().unwrap().to_owned());
    names.collect()
}

async fn answered_for_developers(desktop: &Desktop) -> Vec<&'static str> {
    let mut names = desktop.desk.answered().await;
    names.retain(|name| name.starts_with("dev:"));
    names
}

#[cfg(not(feature = "devtools"))]
mod without_the_tools {
    use super::*;

    // runs-here: it listens on 127.0.0.1 alone, and starts no process
    #[tokio::test]
    async fn no_tool_no_message_and_no_server_is_there() {
        let desktop = start();
        let tools = tools_of_an_agent(&desktop).await;
        assert!(tools.iter().any(|name| name == "kangentic_create_task"));
        assert!(
            !tools.iter().any(|name| name.starts_with(TOOLS)),
            "{tools:?}"
        );
        assert_eq!(answered_for_developers(&desktop).await, Vec::<&str>::new());
        let project = desktop.project_path().await;
        desktop.desk.finish().await;
        let lockfile = Path::new(&project).join(".kangentic").join("preview.lock");
        assert!(!lockfile.exists());
    }
}

#[cfg(feature = "devtools")]
mod with_the_tools {
    use std::collections::BTreeSet;

    use kangentic_devtools_screens::messages::{
        CreateEphemeralProject, SeedGitChanges, SeedKnowledgeGraph, SeedLargeConversation,
        SeedUsageData, SimulateLowMemory,
    };

    use kangentic_artifact_viewer::bridge::messages::knowledge_graph;
    use tokio::net::TcpStream;

    use super::super::git_messages::fill_repository;
    use super::super::original::until_written;
    use super::super::tool_server_asked::asked_over_http;
    use super::*;

    /// The server that inspects this core, by what the core writes into the project.
    async fn server(desktop: &Desktop) -> (std::path::PathBuf, u16) {
        let project = desktop.project_path().await;
        let lockfile = Path::new(&project).join(".kangentic").join("preview.lock");
        let written = until_written(&lockfile, "\"port\"").await;
        assert_eq!(written["pid"], std::process::id());
        assert_eq!(written["projectId"], json!(desktop.project_id().await));
        let port = written["port"].as_u64().unwrap();
        (lockfile, u16::try_from(port).unwrap())
    }

    async fn asks(port: u16, request: &str, body: &Value) -> (u16, Value) {
        let body = if request.starts_with("GET") {
            String::new()
        } else {
            body.to_string()
        };
        let length = body.len();
        let request = format!(
            "{request} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\
             Content-Type: application/json\r\nContent-Length: {length}\r\n\r\n{body}"
        );
        let answer = asked_over_http(&format!("127.0.0.1:{port}"), &request).await;
        let (head, body) = answer.split_once("\r\n\r\n").unwrap();
        let status = head.split(' ').nth(1).unwrap().parse().unwrap();
        (status, serde_json::from_str(body).unwrap_or(Value::Null))
    }

    // runs-here: it listens on 127.0.0.1 alone, and the only process is git, in a temp folder
    #[tokio::test]
    async fn the_server_answers_for_this_core_and_goes_with_it() {
        let desktop = start();
        let (lockfile, port) = server(&desktop).await;

        let (status, info) = asks(port, "GET /info", &json!({})).await;
        assert_eq!(status, 200, "{info}");
        let project = desktop.project_path().await;
        assert_eq!(info["worktreePath"], json!(project), "{info}");
        assert_eq!(info["pid"], std::process::id(), "{info}");
        for route in ["/process-metrics", "/event-loop-lag"] {
            let (status, answer) = asks(port, &format!("GET {route}"), &json!({})).await;
            assert_eq!(status, 200, "{route}: {answer}");
        }

        // The core has no sessions here, and says so in the words of the original.
        for (route, kind) in [
            ("/engine-state", "no-session-manager"),
            ("/memory-census", "census-unavailable"),
        ] {
            let (status, answer) = asks(port, &format!("GET {route}"), &json!({})).await;
            let said = &answer["error"]["kind"];
            assert_eq!((status, said), (503, &json!(kind)), "{answer}");
        }

        // No window's program is there, so what needs its page says that there is none.
        let (status, answer) = asks(port, "GET /screenshot", &json!({})).await;
        let kind = &answer["error"]["kind"];
        assert_eq!((status, kind), (503, &json!("no-main-window")), "{answer}");

        desktop.desk.finish().await;
        assert!(!lockfile.exists(), "the end takes the file away");
        assert!(TcpStream::connect(("127.0.0.1", port)).await.is_err());
    }

    /// Another address of this computer that never leaves it. A server on every address would answer there too, and
    /// Windows would cover the screen with a question.
    // runs-here: it listens on 127.0.0.1 alone, and the only process is git, in a temp folder
    #[tokio::test]
    async fn the_server_listens_on_one_address() {
        let desktop = start();
        let (_, port) = server(&desktop).await;
        assert!(TcpStream::connect(("127.0.0.1", port)).await.is_ok());
        let elsewhere = TcpStream::connect(("127.0.0.2", port));
        let elsewhere = tokio::time::timeout(Duration::from_secs(5), elsewhere).await;
        assert!(!matches!(elsewhere, Ok(Ok(_))), "it answers on 127.0.0.2");
    }

    // runs-here: it listens on 127.0.0.1 alone, and the only process is git, in a temp folder
    #[tokio::test]
    async fn an_agent_has_the_tools_and_finds_this_core() {
        let desktop = start();
        fill_repository(Path::new(&desktop.project_path().await));
        let tools = tools_of_an_agent(&desktop).await;
        let tools: BTreeSet<&str> = tools
            .iter()
            .filter_map(|name| name.strip_prefix(TOOLS))
            .collect();
        let original = repository_file("src/devtools/mcp/preview-tools.ts");
        let mut expected: BTreeSet<&str> = names_after(&original, "'kangentic_devtools_").collect();
        // The port has no React Query to show the queries of.
        assert!(expected.remove("react_query"));
        assert_eq!(tools, expected);
        server(&desktop).await;
        let agent = Agent::of(&desktop).await;
        let listed = agent
            .does("kangentic_devtools_list_instances", json!({}))
            .await;
        assert!(listed.contains(&desktop.project_id().await), "{listed}");
    }

    #[tokio::test]
    async fn only_a_preview_knows_its_messages() {
        let desktop = start();
        assert_eq!(answered_for_developers(&desktop).await, Vec::<&str>::new());
    }

    impl Desktop {
        async fn seeds<R: Request>(&self, fields: Value) -> Answer<R::Answer> {
            let page = SenderPage {
                id: 1,
                is_destroyed: false,
            };
            self.desk.ask_as_a_preview::<R>(page, message(fields)).await
        }
    }

    // runs-here: the only process is git, in temp folders
    #[tokio::test]
    async fn a_preview_fills_itself() {
        let desktop = start();
        let project = desktop.project_path().await;
        fill_repository(Path::new(&project));

        // Before the start names the folder there is nothing to copy.
        let refused = desktop.seeds::<CreateEphemeralProject>(json!({})).await;
        assert_eq!(
            refused.unwrap_err().message,
            "The app is not initialized yet."
        );

        let folder = project.clone();
        let names = move |desk: &Desk| Ok(desk.developer.register_preview_tools(&folder).is_ok());
        assert!(desktop.desk.ask(names).await.unwrap());
        let clone = desktop
            .seeds::<CreateEphemeralProject>(json!({}))
            .await
            .unwrap();
        let inside = Path::new(&project)
            .parent()
            .unwrap()
            .join("preview-projects");
        assert!(Path::new(&clone.path).starts_with(inside), "{}", clone.path);
        assert_ne!(clone.path, project);
        // The clone fills itself behind the answer, and a seed that comes meanwhile fails on git's lock. So it does in the
        // original.
        let filled = Path::new(&clone.path).join(".git/kangentic-preview-filled");
        let is_filled = async {
            while !filled.exists() {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(30), is_filled)
            .await
            .unwrap();
        let changed = json!({ "targetPaths": [clone.path] });
        let changed = desktop.seeds::<SeedGitChanges>(changed).await.unwrap();
        assert_eq!((changed.repos, &*changed.dir), (Number::new(1.0), "seed-1"));

        let days = json!({ "days": 3 });
        let used = desktop.seeds::<SeedUsageData>(days).await.unwrap();
        // The turns go through the worker with the index.
        assert!(
            used.sessions.get() > 0.0 && used.turns.get() > 0.0,
            "{used:?}"
        );

        let count = json!({ "count": 4 });
        let written = desktop.seeds::<SeedLargeConversation>(count).await.unwrap();
        // The port's own folder for the user's home, and never the real one.
        let home = desktop.guard.data_dir().join("home");
        let written = std::fs::canonicalize(&written.file_path).unwrap();
        assert!(written.starts_with(std::fs::canonicalize(home).unwrap()));

        desktop
            .seeds::<SimulateLowMemory>(json!({ "on": true }))
            .await
            .unwrap();
    }

    // runs-here: the only process is git, in temp folders
    #[tokio::test]
    async fn the_first_seed_of_the_graph_draws_its_map() {
        let desktop = start();
        let _ = desktop.project_path().await;
        let few = json!({ "options": { "documentCount": 12, "embeddingBacklog": 0 } });
        let seeded = desktop.seeds::<SeedKnowledgeGraph>(few).await.unwrap();
        assert_eq!(seeded.documents, Number::new(12.0));
        let nothing_known = json!({ "projectId": null, "knownProjectionKey": null });
        let map = desktop
            .send::<knowledge_graph::GraphSnapshot>(nothing_known)
            .await
            .unwrap();
        let map = serde_json::to_value(map).unwrap();
        // The seeded conversations have no file. One that an indexing pass has reached counts as one whose source is gone.
        let counted = |bucket: &str| map["coverage"][bucket]["documents"].as_u64().unwrap();
        let searchable = counted("indexed") + counted("sourceMissingButSearchable");
        assert_eq!(searchable, 12, "{map}");
        let drawn: Value = serde_json::from_str(map["projectionJson"].as_str().unwrap()).unwrap();
        assert_eq!(drawn["nodes"].as_array().unwrap().len(), 12);
    }
}
