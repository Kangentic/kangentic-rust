//! The tools of agents, asked over the network as an agent asks them, with the address that the core writes for agents
//! into the project. What is expected is what the tools of 0.74.0 do to the board, but that no agent starts.

use kangentic_shared_types::McpConnectionCheck;
use kangentic_window_api::messages::mcp_server::CheckConnection;
use kangentic_window_api::messages::{project_boards, workflows};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;

use super::board_messages::cell;
use super::git_messages::{fill_repository, git};
use super::original::until_written;
use super::*;

/// The whole answer to one request, once the server hangs up.
pub async fn asked_over_http(host: &str, request: &str) -> String {
    let asks = async {
        let mut connection = TcpStream::connect(host).await.unwrap();
        connection.write_all(request.as_bytes()).await.unwrap();
        let mut answer = String::new();
        connection.read_to_string(&mut answer).await.unwrap();
        answer
    };
    // An answer takes a quarter of a second at most. With no memory left on the computer one took over 20 s.
    let answer = tokio::time::timeout(Duration::from_secs(60), asks).await;
    assert!(answer.is_ok(), "no answer to {request}");
    answer.unwrap()
}

/// What an agent knows of the server.
pub struct Agent {
    host: String,
    path: String,
    token: String,
}

impl Agent {
    /// Reads the file that the core writes for agents.
    pub async fn of(desktop: &Desktop) -> Self {
        Self::at(desktop.project_path().await).await
    }

    /// As [`Self::of`], for the project in this folder.
    pub async fn at(project: String) -> Self {
        let file = Path::new(&project)
            .join(".kangentic")
            .join("mcp-config.json");
        let written = until_written(&file, "http://").await;
        let server = &written["mcpServers"]["kangentic"];
        let url = server["url"]
            .as_str()
            .unwrap()
            .strip_prefix("http://")
            .unwrap();
        let (host, path) = url.split_once('/').unwrap();
        Self {
            host: host.to_owned(),
            path: format!("/{path}"),
            token: server["headers"]["X-Kangentic-Token"]
                .as_str()
                .unwrap()
                .to_owned(),
        }
    }

    /// The whole answer to one request.
    async fn post(&self, token: &str, body: &Value) -> String {
        let body = body.to_string();
        let (host, path, length) = (&self.host, &self.path, body.len());
        let request = format!(
            "POST {path} HTTP/1.1\r\nHost: {host}\r\nX-Kangentic-Token: {token}\r\nConnection: close\r\n\
             Accept: application/json, text/event-stream\r\nContent-Type: application/json\r\n\
             Content-Length: {length}\r\n\r\n{body}"
        );
        asked_over_http(host, &request).await
    }

    /// The result of one method.
    pub async fn asks(&self, method: &str, params: Value) -> Value {
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
        let answer = self.post(&self.token, &body).await;
        let (_, body) = answer.split_once("\r\n\r\n").unwrap();
        let mut answer: Value = serde_json::from_str(body).unwrap_or_else(|_| panic!("{answer}"));
        answer["result"].take()
    }

    /// The text of a tool's answer, and whether it is an error.
    async fn call(&self, tool: &str, arguments: Value) -> (String, bool) {
        let params = json!({ "name": tool, "arguments": arguments });
        let result = self.asks("tools/call", params).await;
        let text = result["content"][0]["text"].as_str();
        let text = text.unwrap_or_else(|| panic!("{result}")).to_owned();
        (text, result["isError"].as_bool().unwrap_or(false))
    }

    /// The text of an answer that is no error.
    pub async fn does(&self, tool: &str, arguments: Value) -> String {
        let (text, is_error) = self.call(tool, arguments).await;
        assert!(!is_error, "{tool}: {text}");
        text
    }
}

/// An agent that takes a group or a board for a project hears what to pass instead.
// runs-here: it listens on 127.0.0.1 alone, and the only process is git, in a temp folder
#[tokio::test]
async fn an_agent_reads_which_groups_and_boards_there_are() {
    let desktop = start();
    fill_repository(Path::new(&desktop.project_path().await));
    let input = json!({ "input": { "name": "Work" } });
    let group = desktop.send::<project_groups::Create>(input).await.unwrap();
    let current = desktop.send::<project_messages::GetCurrent>(json!({}));
    let project = current.await.unwrap().unwrap().id;
    let asked = json!({ "projectId": project, "groupId": group.id });
    let grouped = desktop.send::<project_messages::SetGroup>(asked).await;
    grouped.unwrap();
    let asked = json!({ "projectId": project, "input": { "name": "Bugfix" } });
    desktop.send::<project_boards::Create>(asked).await.unwrap();

    let agent = Agent::of(&desktop).await;
    let listed = agent.does("kangentic_list_projects", json!({})).await;
    for name in ["Work", "Test project", "Default", "Bugfix"] {
        assert!(listed.contains(name), "{name}: {listed}");
    }
    for (name, kind) in [("Work", "group"), ("Bugfix", "board")] {
        let asked = json!({ "project": name });
        let (why, is_error) = agent.call("kangentic_list_tasks", asked).await;
        assert!(is_error, "{why}");
        let words = format!("\"{name}\" is a {kind}, not a project.");
        assert!(why.contains(&words), "{why}");
        assert!(why.contains("Test project"), "{why}");
    }
}

// runs-here: it listens on 127.0.0.1 alone, and the only process is git, in a temp folder
#[tokio::test]
async fn an_agent_changes_the_board_that_the_windows_see() {
    let desktop = start();
    fill_repository(Path::new(&desktop.project_path().await));
    let agent = Agent::of(&desktop).await;

    let made = json!({ "title": "From an agent", "description": "Its words", "column": "To Do" });
    agent.does("kangentic_create_task", made).await;
    assert_eq!(desktop.titles("To Do").await, ["From an agent"]);
    let number = cell(&desktop, "SELECT CAST(display_id AS TEXT) FROM tasks")
        .await
        .unwrap();

    let changed = json!({ "taskId": number, "title": "Another name" });
    agent.does("kangentic_update_task", changed).await;
    assert_eq!(desktop.titles("To Do").await, ["Another name"]);
    let words = cell(&desktop, "SELECT description FROM tasks").await;
    assert_eq!(words.as_deref(), Some("Its words"));

    let listed = agent
        .does("kangentic_list_tasks", json!({ "column": "To Do" }))
        .await;
    assert!(listed.contains("Another name"), "{listed}");

    let moved = json!({ "taskId": number, "column": "Planning" });
    let is_told = |push: &SentPush| push.read::<task_messages::OnUpdatedByAgent>().is_some();
    let moves = async {
        agent.does("kangentic_move_task", moved).await;
    };
    let heard = desktop.heard(moves, is_told).await;
    let reloads = |push: &SentPush| push.read::<task_messages::OnSessionResync>().is_some();
    assert!(heard.iter().any(reloads), "the board is read again too");
    assert_eq!(desktop.titles("Planning").await, ["Another name"]);
    let origin = cell(
        &desktop,
        "SELECT origin FROM task_moves ORDER BY rowid DESC LIMIT 1",
    )
    .await;
    assert_eq!(origin.as_deref(), Some("agent"));
    assert_eq!(
        cell(&desktop, "SELECT id FROM sessions").await,
        None,
        "no agent starts"
    );

    agent
        .does("kangentic_delete_task", json!({ "taskId": number }))
        .await;
    assert_eq!(cell(&desktop, "SELECT id FROM tasks").await, None);
}

/// Some tools change a board's file themselves, so they go after what a window asked of it before.
// runs-here: it listens on 127.0.0.1 alone, and starts no process
#[tokio::test]
async fn a_tool_waits_for_the_board_files() {
    let desktop = start();
    let agent = Agent::of(&desktop).await;
    let release = desktop.hold_board_files(|_| {}).await;
    let mut asks = std::pin::pin!(agent.does("kangentic_list_board_profiles", json!({})));
    let waits = tokio::time::timeout(Duration::from_millis(300), &mut asks).await;
    assert!(waits.is_err(), "a window's work with the files is not done");
    desktop.columns().await;
    drop(release);
    asks.await;
}

// runs-here: it listens on 127.0.0.1 alone, and starts no process
#[tokio::test]
async fn the_windows_hear_of_a_profile_and_a_backlog_item_of_an_agent() {
    let desktop = start();
    let agent = Agent::of(&desktop).await;
    let project = desktop.project_id().await;

    let columns = json!({ "Planning": { "effort": "high" } });
    let profile = json!({ "name": "Heavy", "columns": columns });
    let makes = async {
        agent.does("kangentic_create_board_profile", profile).await;
    };
    let is_told = |push: &SentPush| {
        push.read::<board_config::OnBoardProfilesChanged>()
            .is_some()
    };
    let heard = desktop.heard(makes, is_told).await;
    let told: board_config::OnBoardProfilesChanged = heard.last().unwrap().read().unwrap();
    assert_eq!(told.project_id, project);
    let kept = desktop
        .send::<board_config::GetBoardProfiles>(json!({ "projectId": null }))
        .await
        .unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].name, "Heavy");

    let item = json!({ "title": "For later", "description": "", "column": "Backlog" });
    let adds = async {
        agent.does("kangentic_create_task", item).await;
    };
    let is_told = |push: &SentPush| push.read::<messages::backlog::OnChangedByAgent>().is_some();
    let heard = desktop.heard(adds, is_told).await;
    let told: messages::backlog::OnChangedByAgent = heard.last().unwrap().read().unwrap();
    assert_eq!(told.project_id, Some(project));
    let title = cell(&desktop, "SELECT title FROM backlog_tasks").await;
    assert_eq!(title.as_deref(), Some("For later"));
}

// runs-here: it listens on 127.0.0.1 alone, and the only process is git, in a temp folder
#[tokio::test]
async fn an_agent_links_a_pull_request_and_an_issue_to_a_task() {
    let desktop = start();
    fill_repository(Path::new(&desktop.project_path().await));
    let agent = Agent::of(&desktop).await;
    let made = json!({ "title": "Has links", "description": "", "column": "To Do" });
    agent.does("kangentic_create_task", made).await;
    let number = cell(&desktop, "SELECT CAST(display_id AS TEXT) FROM tasks")
        .await
        .unwrap();
    let asked = |more: Value| {
        let mut asked = json!({ "taskId": number });
        asked
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        asked
    };

    let sessions = agent
        .does("kangentic_list_sessions", asked(json!({})))
        .await;
    assert_eq!(sessions, "No sessions for \"Has links\".");

    // No program that asks a host may start here, so the answer is about that. What the agent named stays.
    let named = json!({ "prUrl": "https://github.com/acme/app/pull/7/files" });
    agent.call("kangentic_link_pr", asked(named)).await;
    let sql = "SELECT pr_url || ' ' || pr_number FROM tasks";
    assert_eq!(
        cell(&desktop, sql).await.as_deref(),
        Some("https://github.com/acme/app/pull/7 7")
    );
    let (refused, is_error) = agent
        .call(
            "kangentic_link_pr",
            asked(json!({ "prUrl": "https://example.com/7" })),
        )
        .await;
    assert!(is_error, "{refused}");
    let words = "prUrl \"https://example.com/7\" is not a pull request link Kangentic can read.";
    assert!(refused.contains(words), "{refused}");

    let issue = "https://github.com/acme/app/issues/12";
    let linked = agent
        .does("kangentic_link_issue", asked(json!({ "issue": issue })))
        .await;
    let words = format!(
        "Linked #12 (its title could not be read yet; it fills in later) to \"Has links\": {issue}"
    );
    assert_eq!(linked, words);
    let again = agent
        .does("kangentic_link_issue", asked(json!({ "issue": issue })))
        .await;
    assert_eq!(again, "#12 is already linked to \"Has links\".");
    let gone = json!({ "issue": "#12", "remove": true });
    let removed = agent.does("kangentic_link_issue", asked(gone)).await;
    assert_eq!(
        removed,
        "Removed issue #12 from \"Has links\". Its issues: none."
    );
}

/// The owner's yes is read from the session that the address ends with, and none runs here.
// runs-here: it listens on 127.0.0.1 alone, and the only process is git, in a temp folder
#[tokio::test]
async fn an_agent_whose_session_is_not_there_has_no_yes_of_the_owner() {
    let desktop = start();
    let project = desktop.project_path().await;
    let folder = Path::new(&project);
    fill_repository(folder);
    let mut agent = Agent::of(&desktop).await;
    agent.path += "/made-up";
    let task = desktop.create("The lid", "Planning").await;
    let checkout = desktop.give_worktree(&task, folder).await;
    std::fs::write(checkout.join("lid.txt"), "round\n").unwrap();
    git(&checkout, &["add", "lid.txt"]);
    let back = json!({ "taskId": task.id, "column": "To Do" });
    let (told, _) = agent.call("kangentic_move_task", back.clone()).await;
    assert!(told.contains("work: 1 uncommitted file."), "{told}");
    // A task that does not know where its branch began is compared with the project's branch.
    cell(&desktop, "UPDATE tasks SET resolved_base_branch = NULL").await;
    git(&checkout, &["commit", "-q", "-m", "lid"]);
    let (told, _) = agent.call("kangentic_move_task", back).await;
    assert!(told.contains("1 commit on work not on main."), "{told}");
    let page = folder.join("lid.html").display().to_string();
    std::fs::write(&page, "<p>round</p>").unwrap();
    let page = json!({ "taskId": task.id, "path": page, "name": "Lid" });
    let told = agent.does("kangentic_artifact_save", page).await;
    assert!(told.contains("to save the next version."), "{told}");
    let rule = json!({ "action": "add", "rule": "Use one accent color", "summary": "One color" });
    let (told, _) = agent.call("kangentic_design_guide", rule).await;
    assert!(told.contains("This session has neither."), "{told}");
    assert_eq!(desktop.titles("Planning").await, ["The lid"]);
}

/// Two agents that got one port would each take the other's page for their own.
// runs-here: it listens on 127.0.0.1 alone, and starts no process
#[tokio::test]
async fn a_port_belongs_to_one_task_until_that_task_is_deleted() {
    let desktop = start();
    let agent = Agent::of(&desktop).await;
    let mut numbers = Vec::new();
    for title in ["First", "Second"] {
        desktop.create(title, "To Do").await;
        let sql = "SELECT CAST(MAX(display_id) AS TEXT) FROM tasks";
        numbers.push(cell(&desktop, sql).await.unwrap());
    }
    let reserve = async |task: &str, count: u8| -> Vec<u16> {
        let asked = json!({ "taskId": task, "count": count });
        let told = agent.does("kangentic_reserve_dev_ports", asked).await;
        let ports = told
            .strip_prefix("Reserved ports ")
            .and_then(|rest| rest.split_once(" for this task."));
        let (ports, _) = ports.unwrap_or_else(|| panic!("{told}"));
        let ports = ports.split(", ").map(|port| port.parse().unwrap());
        ports.collect()
    };
    let check = async |task: &str, ports: &[u16]| {
        let asked = json!({ "taskId": task, "ports": ports });
        agent.does("kangentic_check_dev_ports", asked).await
    };

    let own = reserve(&numbers[0], 2).await;
    assert_eq!(own.len(), 2);
    assert_eq!(reserve(&numbers[0], 2).await, own, "it keeps its ports");
    let others = reserve(&numbers[1], 2).await;
    assert!(others.iter().all(|port| !own.contains(port)), "{others:?}");

    let seen = check(&numbers[0], &others[..1]).await;
    let expected = format!("Reserved by this task: {} (yours", own[0]);
    assert!(seen.starts_with(&expected), "{seen}");
    let expected = format!("Also checked: {} (reserved by another task", others[0]);
    assert!(seen.contains(&expected), "{seen}");

    let gone = json!({ "taskId": numbers[0] });
    agent.does("kangentic_delete_task", gone).await;
    let seen = check(&numbers[1], &own).await;
    assert!(!seen.contains("reserved by another task"), "{seen}");
}

// runs-here: it listens on 127.0.0.1 alone, and the only process is git, in a temp folder
#[tokio::test]
async fn a_task_that_an_agent_puts_in_a_working_column_gets_its_worktree() {
    let desktop = start();
    fill_repository(Path::new(&desktop.project_path().await));
    let agent = Agent::of(&desktop).await;
    let made = json!({ "title": "Work on it", "description": "", "column": "Planning" });
    agent.does("kangentic_create_task", made).await;
    let made = async {
        loop {
            if let Some(worktree) = cell(&desktop, "SELECT worktree_path FROM tasks").await {
                break worktree;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    let worktree = tokio::time::timeout(Duration::from_secs(60), made)
        .await
        .unwrap();
    assert!(Path::new(&worktree).join("changed.txt").is_file());
    let listed = agent.does("kangentic_list_worktrees", json!({})).await;
    assert!(listed.contains("work-on-it-"), "{listed}");
}

// runs-here: it listens on 127.0.0.1 alone, and the only process is git, in a temp folder
#[tokio::test]
async fn an_agent_adds_a_project_only_inside_the_test_folder() {
    let desktop = start();
    let agent = Agent::of(&desktop).await;
    let inside = Path::new(&desktop.project_path().await).with_file_name("added");
    std::fs::create_dir_all(&inside).unwrap();
    fill_repository(&inside);
    let asked = json!({ "path": inside.display().to_string(), "name": "Added" });
    agent.does("kangentic_register_project", asked).await;
    let listed = agent.does("kangentic_list_projects", json!({})).await;
    assert!(listed.contains("Added"), "{listed}");
    assert!(!git(&inside, &["branch", "--show-current"]).is_empty());

    // The helper puts its remote beside the repository.
    let elsewhere = tempfile::tempdir().unwrap();
    let outside = elsewhere.path().join("outside");
    std::fs::create_dir(&outside).unwrap();
    fill_repository(&outside);
    let before = names_in(&outside);
    let asked = json!({ "path": outside.display().to_string(), "name": "Outside" });
    let (why, is_error) = agent.call("kangentic_register_project", asked).await;
    assert!(is_error, "{why}");
    let listed = agent.does("kangentic_list_projects", json!({})).await;
    assert!(!listed.contains("Outside"), "{listed}");
    assert_eq!(names_in(&outside), before);
}

/// No agent runs here, so the user's yes cannot be read, and the question ends at the left panel.
// runs-here: it listens on 127.0.0.1 alone, and the only process is git, in a temp folder
#[tokio::test]
async fn an_agent_deletes_no_project_without_a_yes_and_never_its_own() {
    let desktop = start();
    let agent = Agent::of(&desktop).await;
    let (why, is_error) = agent
        .call(
            "kangentic_delete_project",
            json!({ "project": "Test project" }),
        )
        .await;
    assert!(is_error && why.contains("the project it works in"), "{why}");

    let other = Path::new(&desktop.project_path().await).with_file_name("other");
    std::fs::create_dir_all(&other).unwrap();
    fill_repository(&other);
    let asked = json!({ "path": other.display().to_string(), "name": "Other" });
    agent.does("kangentic_register_project", asked).await;
    let delete = async || {
        let asked = json!({ "project": "Other" });
        let (why, is_error) = agent.call("kangentic_delete_project", asked).await;
        assert!(is_error, "{why}");
        why
    };
    let why = delete().await;
    assert!(why.contains("in Kangentic's left panel"), "{why}");

    // Without this it would be the same answer, and the check is what keeps the work.
    let checkout = other.join(".kangentic").join("worktrees").join("7");
    let folder = checkout.display().to_string();
    git(&other, &["worktree", "add", "-q", "-b", "seven", &folder]);
    std::fs::write(checkout.join("new.txt"), "x").unwrap();
    let why = delete().await;
    assert!(why.contains("These have uncommitted files: 7."), "{why}");

    let listed = agent.does("kangentic_list_projects", json!({})).await;
    assert!(listed.contains("Other"), "{listed}");
}

/// The left panel shows what came of each call, and nothing goes without the user.
// runs-here: it listens on 127.0.0.1 alone, and the only process is git, in a temp folder
#[tokio::test]
async fn an_agent_puts_the_left_panel_in_order_and_makes_boards() {
    let desktop = start();
    fill_repository(Path::new(&desktop.project_path().await));
    let agent = Agent::of(&desktop).await;
    let does = async |tool: &str, asked: Value| agent.does(tool, asked).await;
    let refuses = async |tool: &str, asked: Value| {
        let (why, is_error) = agent.call(tool, asked).await;
        assert!(is_error, "{tool}: {why}");
        why
    };

    let makes = async {
        does("kangentic_create_group", json!({ "name": "Work" })).await;
    };
    let hears = |push: &SentPush| push.read::<project_messages::OnListChanged>().is_some();
    desktop.heard(makes, hears).await;
    does("kangentic_create_group", json!({ "name": "Play" })).await;
    let asked = json!({ "group": "play", "name": "Home", "position": 1 });
    let told = does("kangentic_update_group", asked).await;
    assert!(told.contains("\"Home\", \"Work\""), "{told}");

    let asked = json!({ "group": "home", "name": "Renamed", "position": 1 });
    does("kangentic_update_project", asked).await;
    let projects = desktop.send::<project_messages::List>(json!({}));
    let project = projects.await.unwrap().remove(0);
    assert_eq!(project.name, "Renamed");
    let groups = desktop.send::<project_groups::List>(json!({}));
    let home = groups.await.unwrap().remove(0);
    assert_eq!(
        (&*home.name, Some(&*home.id)),
        ("Home", project.group_id.as_deref())
    );

    let asked = json!({ "group": "Home" });
    let why = refuses("kangentic_delete_group", asked).await;
    assert!(why.contains("in Kangentic's left panel"), "{why}");

    does("kangentic_create_board", json!({ "name": "Bugfix" })).await;
    let mut copy = json!({ "name": "Copy", "sourceProject": "Renamed" });
    let why = refuses("kangentic_create_board", copy.clone()).await;
    assert!(
        why.contains("\"Default\"") && why.contains("\"Bugfix\""),
        "{why}"
    );
    copy["sourceBoard"] = json!("default");
    let told = does("kangentic_create_board", copy).await;
    assert!(told.contains("a copy of \"Default\""), "{told}");
    let asked = json!({ "board": "copy", "position": 1 });
    let told = does("kangentic_update_board", asked).await;
    assert!(told.contains("\"Copy\", \"Default\", \"Bugfix\""), "{told}");
    let why = refuses("kangentic_delete_board", json!({ "board": "Copy" })).await;
    assert!(why.contains("in Kangentic's left panel"), "{why}");
    let listed = does("kangentic_list_projects", json!({})).await;
    for name in ["Home", "Copy"] {
        assert!(listed.contains(name), "{name}: {listed}");
    }

    // With several boards a task goes to the one that is named, and to none by a guess.
    let mut asked = json!({ "title": "Which?" });
    let why = refuses("kangentic_create_task", asked.clone()).await;
    assert!(
        why.contains("This project has several boards: \"Copy\", \"Default\", \"Bugfix\"."),
        "{why}"
    );
    asked["board"] = json!("bugfix");
    let told = does("kangentic_create_task", asked).await;
    assert!(told.contains("on the \"Bugfix\" board"), "{told}");
    let asked = json!({ "taskId": "1", "board": "copy" });
    let told = does("kangentic_move_task", asked).await;
    assert!(told.contains("on the \"Copy\" board"), "{told}");
}

/// The cases of `mcp-closed-project-files.test.ts`. A change writes the database to the board's file, and the database of a
/// project that is not open has not seen the pull.
// runs-here: it listens on 127.0.0.1 alone, and the only process is git, in a temp folder
#[tokio::test]
async fn a_change_in_a_closed_project_keeps_what_a_pull_brought_to_its_board_file() {
    let desktop = start();
    let agent = Agent::of(&desktop).await;
    let closed = Path::new(&desktop.project_path().await).with_file_name("closed");
    std::fs::create_dir_all(&closed).unwrap();
    fill_repository(&closed);
    let asked = json!({ "path": closed.display().to_string(), "name": "Closed" });
    agent.does("kangentic_register_project", asked).await;
    let does = async |tool: &str, mut asked: Value| {
        asked["project"] = json!("Closed");
        agent.does(tool, asked).await;
    };
    // The first change writes the file.
    does("kangentic_create_column", json!({ "name": "First" })).await;

    let file = closed.join("kangentic.json");
    let read = || serde_json::from_slice::<Value>(&std::fs::read(&file).unwrap()).unwrap();
    let pulled_settings =
        |number: usize| json!({ format!("Pulled {number}"): { "effort": "high" } });
    let changes = [
        (
            "kangentic_update_column",
            json!({ "column": "Planning", "color": "#abcdef" }),
        ),
        ("kangentic_create_column", json!({ "name": "QA" })),
        (
            "kangentic_delete_column",
            json!({ "column": "Code Review" }),
        ),
        (
            "kangentic_set_automations",
            json!({ "column": "Planning", "automations": [] }),
        ),
        (
            "kangentic_create_board_profile",
            json!({ "name": "Heavy", "columns": pulled_settings(4) }),
        ),
        (
            "kangentic_update_board_profile",
            json!({ "profile": "Heavy", "columns": pulled_settings(5) }),
        ),
        (
            "kangentic_delete_board_profile",
            json!({ "profile": "Heavy" }),
        ),
    ];
    for (number, (tool, asked)) in changes.into_iter().enumerate() {
        let mut pulled = read();
        let column = json!({
            "id": format!("pulled-{number}"),
            "name": format!("Pulled {number}"),
            "color": "#123456",
        });
        pulled["columns"].as_array_mut().unwrap().insert(1, column);
        std::fs::write(&file, pulled.to_string()).unwrap();

        does(tool, asked).await;

        let kept = read();
        let ids = kept["columns"].as_array().unwrap().iter();
        let ids: Vec<&str> = ids.filter_map(|column| column["id"].as_str()).collect();
        for earlier in 0..=number {
            let id = format!("pulled-{earlier}");
            assert!(ids.contains(&&*id), "{tool} lost {id}: {ids:?}");
        }
    }
    assert_eq!(read()["columns"][1]["id"], json!("pulled-6"));
}

/// What is in a folder.
fn names_in(folder: &Path) -> std::collections::BTreeSet<std::ffi::OsString> {
    let entries = std::fs::read_dir(folder).unwrap();
    entries.map(|entry| entry.unwrap().file_name()).collect()
}

// runs-here: it listens on 127.0.0.1 alone, and starts no process
#[tokio::test]
async fn an_agent_attaches_only_a_file_of_a_test_project() {
    let desktop = start();
    let agent = Agent::of(&desktop).await;
    let inside = Path::new(&desktop.project_path().await).join("notes.txt");
    std::fs::write(&inside, "ours").unwrap();
    let outside = tempfile::tempdir().unwrap();
    let theirs = outside.path().join("secret.txt");
    std::fs::write(&theirs, "theirs").unwrap();
    let files = [&inside, &theirs].map(|file| json!({ "filePath": file }));
    let asked = json!({ "title": "With files", "description": "", "column": "To Do", "attachments": files });
    let answer = agent.does("kangentic_create_task", asked).await;
    assert!(answer.contains("One file was not attached."), "{answer}");
    let attached = cell(
        &desktop,
        "SELECT group_concat(filename) FROM task_attachments",
    )
    .await;
    assert_eq!(attached.as_deref(), Some("notes.txt"));
}

/// `capabilityGate`, which comes before the look for a page. A switch counts from the next call on.
// runs-here: it listens on 127.0.0.1 alone, and starts no process
#[tokio::test]
async fn an_agent_does_in_the_browser_only_what_the_settings_allow() {
    let desktop = start();
    let agent = Agent::of(&desktop).await;
    let refused = async |settings: Value| {
        let asked = json!({ "config": { "browserAutomation": settings } });
        desktop.send::<config::Set>(asked).await.unwrap();
        let mut refused = Vec::new();
        for (tool, arguments) in [
            ("kangentic_browser_query_dom", json!({})),
            ("kangentic_browser_click", json!({ "selector": "a" })),
            (
                "kangentic_browser_navigate",
                json!({ "url": "https://example.com" }),
            ),
            ("kangentic_browser_eval", json!({ "expression": "1" })),
        ] {
            let (text, is_error) = agent.call(tool, arguments).await;
            assert!(is_error, "{tool} has no page: {text}");
            if text.contains("is turned off") {
                refused.push(tool.trim_start_matches("kangentic_browser_"));
            }
        }
        refused
    };
    // What an agent is told of the browser when it connects.
    let told = async || {
        let hello = json!({ "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": { "name": "trial", "version": "1" } });
        let result = agent.asks("initialize", hello).await;
        let instructions = result["instructions"].as_str().unwrap();
        assert!(instructions.contains("PROJECT"), "{instructions}");
        instructions.contains("kangentic_browser_open_pane")
    };
    let switches = |interaction: bool, navigation: bool, eval: bool| json!({ "enabled": true, "allowInteraction": interaction, "allowNavigation": navigation, "allowEval": eval });
    assert_eq!(refused(json!({})).await, ["eval"]);
    assert!(told().await);
    assert_eq!(
        refused(switches(true, true, true)).await,
        Vec::<&str>::new()
    );
    assert_eq!(refused(switches(false, true, true)).await, ["click"]);
    assert_eq!(refused(switches(true, false, true)).await, ["navigate"]);
    // With the main switch off there is no such tool.
    assert_eq!(
        refused(json!({ "enabled": false })).await,
        Vec::<&str>::new()
    );
    let (text, _) = agent.call("kangentic_browser_query_dom", json!({})).await;
    assert!(text.contains("not found"), "{text}");
    assert!(!told().await);

    // Only pages of this computer.
    let local =
        json!({ "enabled": true, "allowNavigation": true, "restrictNavigationToLocalhost": true });
    desktop
        .send::<config::Set>(json!({ "config": { "browserAutomation": local } }))
        .await
        .unwrap();
    let there = agent.call(
        "kangentic_browser_navigate",
        json!({ "url": "https://example.com" }),
    );
    let here = agent.call(
        "kangentic_browser_navigate",
        json!({ "url": "http://localhost:3000" }),
    );
    let ((there, _), (here, _)) = (there.await, here.await);
    assert_ne!(there, here);
    assert!(there.contains("localhost"), "{there}");
}

/// Asks every tool of the list in the settings. The answer is the names that the server does not have.
async fn tools_missing(desktop: &Desktop) -> Vec<String> {
    let agent = Agent::of(desktop).await;
    let asked = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {} });
    let listed = agent.post(&agent.token, &asked).await;
    let (there, missing): (Vec<&String>, Vec<&String>) = NAMES
        .settings_tools
        .iter()
        .partition(|name| listed.contains(&format!("\"{name}\"")));

    // Without anything it needs a tool says what is missing, and the others answer.
    for name in there {
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": name, "arguments": {} } });
        let answer = agent.post(&agent.token, &body).await;
        assert!(answer.contains("\"jsonrpc\""), "{name}: {answer}");
        assert!(!answer.contains("not available yet"), "{name}: {answer}");
    }
    missing.into_iter().cloned().collect()
}

// runs-here: it listens on 127.0.0.1 alone, and starts no process
#[tokio::test]
async fn every_tool_of_the_settings_list_answers() {
    // These steer the agents that run, and here none does.
    let steering = [
        "kangentic_send_session_message",
        "kangentic_resume_task",
        "kangentic_wait_for_turn",
        "kangentic_get_session_messages_sent",
        "kangentic_mark_background_service",
        "kangentic_get_shell_output",
    ];
    assert_eq!(tools_missing(&start()).await, steering);
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn a_core_with_agents_has_the_tools_that_steer_them() {
    // This one is for a caller with shells of its own that the app hears of, and here nobody says who asks.
    let for_a_session = ["kangentic_mark_background_service"];
    assert_eq!(tools_missing(&start_with_agents()).await, for_a_session);
}

// The plan approval of a column decides what a plan shows of its tasks on that board.
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_page_of_a_workflow_hears_that_an_agent_changed_a_column() {
    let desktop = start_with_agents();
    let project = desktop.project_id().await;
    let agent = Agent::of(&desktop).await;
    let asked = json!({ "projectId": project, "sourceTaskId": null });
    let made = desktop.send::<workflows::Create>(asked).await.unwrap();
    let planned =
        json!({ "projectId": project, "workflowId": made.id, "input": { "title": "Planned" } });
    desktop.send::<workflows::AddTask>(planned).await.unwrap();

    let is_told = |push: &SentPush| push.read::<workflows::OnChanged>().is_some();
    let changes = async {
        let changed = json!({ "column": "Testing", "planApproval": "automatic" });
        agent.does("kangentic_update_column", changed).await;
    };
    let heard = desktop.heard(changes, is_told).await;
    let told = heard
        .last()
        .unwrap()
        .read::<workflows::OnChanged>()
        .unwrap();
    assert_eq!(told.event.workflow_id, made.id);
}

// The original has no window before its server was started, so nobody hears that one did not start which only comes later.
// runs-here: it listens on 127.0.0.1 alone, and starts no process
#[tokio::test]
async fn a_check_that_comes_before_the_server_waits_for_it() {
    let desktop = start_without(services::TOOL_SERVER);
    let checking = desktop.send::<CheckConnection>(json!({ "options": null }));
    tokio::pin!(checking);
    let early = tokio::time::timeout(Duration::from_millis(300), &mut checking).await;
    assert!(early.is_err(), "{early:?}");
    desktop.desk.start_service(services::TOOL_SERVER);
    let checked = checking.await.unwrap();
    assert!(
        matches!(checked, McpConnectionCheck::Connected { .. }),
        "{checked:?}"
    );
    desktop.desk.finish().await;
}

/// The address is one for documents, so no computer has it. Who starts an agent waits for the same as the check does.
// runs-here: the system refuses to listen on that address, and no process starts
#[tokio::test]
async fn a_server_that_cannot_listen_holds_up_nothing_and_the_check_says_why() {
    let desktop = start_without(services::TOOL_SERVER);
    let nowhere = json!({ "config": { "mcpServer": { "bindAddress": "203.0.113.1" } } });
    desktop.send::<config::Set>(nowhere).await.unwrap();
    desktop.desk.start_service(services::TOOL_SERVER);
    let checking = desktop.send::<CheckConnection>(json!({ "options": null }));
    let checked = tokio::time::timeout(Duration::from_secs(60), checking).await;
    assert!(checked.is_ok(), "whoever needs the server waits for ever");
    let checked = checked.unwrap().unwrap();
    let McpConnectionCheck::NotConnected { error, .. } = checked else {
        panic!("it listens on an address that is not here: {checked:?}");
    };
    assert!(error.contains("203.0.113.1"), "{error}");

    desktop.create("Goes on", "To Do").await;
    assert_eq!(desktop.titles("To Do").await, ["Goes on"]);
    desktop.desk.finish().await;
}

// runs-here: it listens on 127.0.0.1 alone, and starts no process
#[tokio::test]
async fn the_page_reaches_the_server_and_a_stranger_does_not() {
    let desktop = start();
    let agent = Agent::of(&desktop).await;
    assert!(agent.host.starts_with("127.0.0.1:"), "{}", agent.host);
    let asked = json!({ "options": { "explicit": true } });
    let checked = desktop.send::<CheckConnection>(asked).await.unwrap();
    assert!(
        matches!(checked, McpConnectionCheck::Connected { .. }),
        "{checked:?}"
    );

    let listing = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" });
    let known = agent.post(&agent.token, &listing).await;
    assert!(known.starts_with("HTTP/1.1 200") && known.contains("kangentic_create_task"));
    let refused = agent.post("a guess", &listing).await;
    assert!(!refused.starts_with("HTTP/1.1 200"), "{refused}");
    assert!(!refused.contains("kangentic_create_task"), "{refused}");

    desktop.desk.finish().await;
    assert!(
        TcpStream::connect(&agent.host).await.is_err(),
        "it ends with the core"
    );
}
