//! A write of several rows that fails between two of them changes nothing, and a list that cannot be read is an
//! error and never an empty one.

use kangentic_database::DatabaseKind::{self, Global, Project};
use kangentic_db_repositories::{
    ActionRepository, AgentAccountRepository, AutomationRepository, AutomationRunRepository,
    BackgroundCallRepository, BacklogRepository, CommandTerminalHistoryRepository,
    DesignGuideDeliveryRepository, IssueLinkOwner, IssueLinkRepository, ProjectGroupRepository,
    ProjectRepository, RemoteItemCacheRepository, SessionRepository, SessionTypedMessageRepository,
    SshHostRepository, SwimlaneRepository, TaskLinkInput, TaskLinkRepository, TaskMoveRepository,
    TaskRepository, TurnWindow, UsageHistoryRepository, UsageWindow, WorkflowCreateInput,
    WorkflowRepository,
};
use kangentic_shared_domain::issue_links::IssueLinkServers;
use kangentic_shared_types::{ExternalSource, Number};
use rusqlite::Connection;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::global::listeners;
use crate::harness::World;

/// Every row of `tables`, as text.
fn rows(connection: &Connection, tables: &[&str]) -> Vec<String> {
    let mut rows = Vec::new();
    for table in tables {
        let sql = format!("SELECT * FROM {table} ORDER BY rowid");
        let mut statement = connection.prepare(&sql).unwrap();
        let columns = statement.column_count();
        let read = statement.query_map([], |row| {
            let values: rusqlite::Result<Vec<rusqlite::types::Value>> =
                (0..columns).map(|index| row.get(index)).collect();
            Ok(format!("{table} {:?}", values?))
        });
        rows.extend(read.unwrap().map(Result::unwrap));
    }
    rows
}

fn refuse(connection: &Connection, at: &str) {
    let trigger =
        format!("CREATE TRIGGER fails BEFORE {at} BEGIN SELECT RAISE(ABORT, 'disk full'); END");
    connection.execute_batch(&trigger).unwrap();
}

#[test]
fn a_host_whose_adding_failed_is_taken_away_whole_or_not_at_all() {
    let world = World::new(Global);
    let listeners = listeners(&world.asked);
    let hosts = SshHostRepository::new(&world.connection, &world.stamps, &listeners, &world.asked);
    world
        .connection
        .execute_batch(
            "INSERT INTO ssh_hosts (id, name, destination, created_at)
               VALUES ('h', 'box', 'dev@box', 't');
             INSERT INTO projects (id, name, path, last_opened, created_at, remote_host_id, position)
               VALUES ('p', 'one', '/one', 't', 't', 'h', 0), ('q', 'two', '/two', 't', 't', NULL, 1);
             INSERT INTO dev_ports (port, project_id, task_id, allocated_at) VALUES (5173, 'p', 'x', 't')",
        )
        .unwrap();
    let tables = ["ssh_hosts", "projects", "dev_ports"];
    let before = rows(&world.connection, &tables);
    for at in [
        "DELETE ON dev_ports",
        "DELETE ON projects",
        "DELETE ON ssh_hosts",
        // The other projects get their new positions last.
        "UPDATE ON projects",
    ] {
        refuse(&world.connection, at);
        assert!(hosts.delete("h").is_err(), "{at}");
        assert_eq!(rows(&world.connection, &tables), before, "{at}");
        world
            .connection
            .execute_batch("DROP TRIGGER fails")
            .unwrap();
    }
}

#[test]
fn what_a_move_runs_and_a_backlog_task_are_changed_whole_or_not_at_all() {
    let world = World::new(Project);
    world
        .connection
        .execute_batch(
            "INSERT INTO actions (id, name, type, config_json, created_at)
               VALUES ('a', 'A', 'kill_session', '{}', 't'), ('b', 'B', 'kill_session', '{}', 't');
             INSERT INTO swimlane_transitions
               SELECT 't', '*', id, 'a', 0 FROM swimlanes WHERE name = 'Planning';
             INSERT INTO backlog_tasks (id, title, position, created_at, updated_at)
               VALUES ('later', 'Later', 0, 't', 't');
             INSERT INTO task_issue_links (id, backlog_task_id, tracker, issue_id, display_id, url, created_at)
               VALUES ('l', 'later', 'github', '1', '#1', 'https://example.com/1', 't')",
        )
        .unwrap();
    let column: String = world
        .connection
        .query_row(
            "SELECT id FROM swimlanes WHERE name = 'Planning'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let tables = ["swimlane_transitions", "backlog_tasks", "task_issue_links"];
    let before = rows(&world.connection, &tables);

    let actions = ActionRepository::new(&world.connection, &world.stamps);
    for at in [
        "DELETE ON swimlane_transitions",
        "INSERT ON swimlane_transitions",
    ] {
        refuse(&world.connection, at);
        let set = actions.set_transitions("*", &column, &["b".to_owned()]);
        assert!(set.is_err(), "{at}");
        assert_eq!(rows(&world.connection, &tables), before, "{at}");
        world
            .connection
            .execute_batch("DROP TRIGGER fails")
            .unwrap();
    }

    refuse(&world.connection, "DELETE ON task_issue_links");
    let backlog = BacklogRepository::new(&world.connection, &world.stamps);
    assert!(backlog.delete("later").is_err());
    assert_eq!(rows(&world.connection, &tables), before);
}

/// An automation names the column it moves a task to. One that kept the old name would move nothing any more.
#[test]
fn a_column_is_renamed_with_the_automations_that_name_it_or_not_at_all() {
    let world = World::new(Project);
    world
        .connection
        .execute_batch(
            r#"INSERT INTO column_automations (id, swimlane_id, "trigger", type, name, config_json, position, created_at, updated_at)
               SELECT 'move', id, 'turn_end', 'move_to_column', 'Move', '{"targetColumn":"Executing"}', 0, 't', 't'
                 FROM swimlanes WHERE name = 'Planning'"#,
        )
        .unwrap();
    let tables = ["swimlanes", "boards", "column_automations"];
    let before = rows(&world.connection, &tables);
    let columns = SwimlaneRepository::new(&world.connection, &world.stamps);
    let all = columns.list_all().unwrap();
    let executing = all.iter().find(|column| column.name == "Executing");
    let rename = || input(json!({ "id": executing.unwrap().id, "name": "Building" }));

    refuse(&world.connection, "UPDATE ON column_automations");
    assert!(columns.update(rename()).is_err());
    assert_eq!(rows(&world.connection, &tables), before);

    world
        .connection
        .execute_batch("DROP TRIGGER fails")
        .unwrap();
    columns.update(rename()).unwrap();
    let target = "SELECT json_extract(config_json, '$.targetColumn') FROM column_automations";
    let target: String = world
        .connection
        .query_row(target, [], |row| row.get(0))
        .unwrap();
    assert_eq!(target, "Building");
}

/// The sweep for leftovers keeps every folder whose session is in this list, so a failed read must not look like
/// a board with no session.
#[test]
fn sessions_that_cannot_be_read_are_an_error_and_not_an_empty_list() {
    let world = World::new(Project);
    let sessions = SessionRepository::new(&world.connection, &world.stamps);
    assert!(sessions.list_all_session_ids().unwrap().is_empty());
    world
        .connection
        .execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE sessions")
        .unwrap();
    assert!(sessions.list_all_session_ids().is_err());
}

#[test]
fn a_new_order_of_a_column_is_saved_whole_or_not_at_all() {
    let world = World::new(Project);
    world
        .connection
        .execute_batch(
            "INSERT INTO tasks (id, title, swimlane_id, position, display_id, created_at, updated_at)
               SELECT 'a', 'a', id, 0, 1, 't', 't' FROM swimlanes WHERE name = 'Planning';
             INSERT INTO tasks (id, title, swimlane_id, position, display_id, created_at, updated_at)
               SELECT 'b', 'b', id, 1, 2, 't', 't' FROM swimlanes WHERE name = 'Planning';
             CREATE TRIGGER fails BEFORE UPDATE ON tasks WHEN NEW.position = 1
               BEGIN SELECT RAISE(ABORT, 'disk full'); END",
        )
        .unwrap();
    let column: String = world
        .connection
        .query_row("SELECT swimlane_id FROM tasks WHERE id = 'a'", [], |row| {
            row.get(0)
        })
        .unwrap();
    let before = rows(&world.connection, &["tasks"]);
    let tasks = TaskRepository::new(&world.connection, &world.stamps);
    // The first one of the new order has its position by the time the second is refused.
    let order = ["b".to_owned(), "a".to_owned()];
    assert!(tasks.reorder_within_swimlane(&column, &order).is_err());
    assert_eq!(rows(&world.connection, &["tasks"]), before);
}

/// Every row of every table that is there, as text.
fn everything(connection: &Connection) -> Vec<String> {
    let sql = "SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name NOT LIKE 'memory_chunks_fts%' ORDER BY name";
    let mut statement = connection.prepare(sql).unwrap();
    let names: Vec<String> = statement
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    rows(connection, &names)
}

fn column_id(world: &World, name: &str) -> String {
    let sql = "SELECT id FROM swimlanes WHERE name = ?";
    world
        .connection
        .query_row(sql, [name], |row| row.get(0))
        .unwrap()
}

/// A value of the app's own type, from its JSON.
fn input<T: DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).unwrap()
}

fn aborts(at: &str) -> String {
    format!("CREATE TRIGGER fails BEFORE {at} BEGIN SELECT RAISE(ABORT, 'disk full'); END")
}

fn tasks(world: &World) -> TaskRepository<'_> {
    TaskRepository::new(&world.connection, &world.stamps)
}

fn usage(world: &World) -> UsageHistoryRepository<'_> {
    UsageHistoryRepository::new(&world.connection, &world.stamps)
}

fn workflows(world: &World) -> WorkflowRepository<'_> {
    WorkflowRepository::new(&world.connection, &world.stamps, &world.asked)
}

fn new_task(world: &World, more: Value) -> bool {
    let mut task = json!({
        "title": "t", "description": "", "swimlane_id": column_id(world, "Planning")
    });
    task.as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    tasks(world).create(input(task)).is_err()
}

fn finished_tasks(world: &World) -> bool {
    tasks(world)
        .list_archived_preview(Number::new(10.0))
        .is_err()
}

fn projects(world: &World, call: impl FnOnce(&ProjectRepository<'_>) -> bool) -> bool {
    let listeners = listeners(&world.asked);
    let asked = &world.asked;
    let projects =
        ProjectRepository::new(&world.connection, &world.stamps, &listeners, asked, asked);
    call(&projects)
}

fn groups(world: &World) -> ProjectGroupRepository<'_> {
    ProjectGroupRepository::new(&world.connection, &world.stamps)
}

fn hosts(world: &World, call: impl FnOnce(&SshHostRepository<'_>) -> bool) -> bool {
    let listeners = listeners(&world.asked);
    let hosts = SshHostRepository::new(&world.connection, &world.stamps, &listeners, &world.asked);
    call(&hosts)
}

/// One call that meets a database that refuses it.
struct Refused {
    name: &'static str,
    /// The rows that are there before.
    rows: &'static str,
    /// What makes one statement of the call fail.
    fails: String,
    /// Whether the call failed.
    call: fn(&World) -> bool,
}

fn refused(
    name: &'static str,
    rows: &'static str,
    fails: impl Into<String>,
    call: fn(&World) -> bool,
) -> Refused {
    Refused {
        name,
        rows,
        fails: fails.into(),
        call,
    }
}

/// A second board beside the home board.
const BOARD: &str =
    "INSERT INTO boards (id, name, position, is_home, created_at) VALUES ('bugs', 'Bugs', 1, 0, 't');
    INSERT INTO swimlanes (id, board_id, name, position, created_at) VALUES ('review', 'bugs', 'Review', 0, 't');";
const TASK: &str =
    "INSERT INTO tasks (id, title, swimlane_id, position, display_id, created_at, updated_at)
    SELECT 'a', 'a', id, 0, 1, 't', 't' FROM swimlanes WHERE name = 'Planning';";
const PROJECT: &str = "INSERT INTO projects (id, name, path, last_opened, created_at, position)
    VALUES ('p', 'one', '/one', 't', 't', 0);";
const GROUP: &str = "INSERT INTO project_groups (id, name, position) VALUES ('g', 'G', 0);";
const HOST: &str = "INSERT INTO ssh_hosts (id, name, destination, created_at)
    VALUES ('h', 'box', 'dev@box', 't');";
const BACKLOG: &str = "INSERT INTO backlog_tasks (id, title, position, created_at, updated_at)
    VALUES ('later', 'Later', 0, 't', 't');";
const WORKFLOW: &str = "INSERT INTO workflows (id, title, created_at) VALUES ('w', 'W', 't');";

fn refusals_of_the_global_database() -> Vec<Refused> {
    vec![
        // The others have moved down by the time the new row is refused.
        refused("project create, positions", PROJECT, aborts("INSERT ON projects"), |world| {
            let project = json!({ "name": "two", "path": "/two" });
            projects(world, |projects| projects.create(&input(project)).is_err())
        }),
        refused(
            "project delete, ports",
            "INSERT INTO dev_ports (port, project_id, task_id, allocated_at) VALUES (5173, 'p', 'x', 't')",
            aborts("DELETE ON dev_ports"),
            |world| projects(world, |projects| projects.delete("p").is_err()),
        ),
        refused(
            "project delete, the others",
            "INSERT INTO projects (id, name, path, last_opened, created_at, position)
               VALUES ('p', 'one', '/one', 't', 't', 0), ('q', 'two', '/two', 't', 't', 1)",
            aborts("UPDATE ON projects"),
            |world| projects(world, |projects| projects.delete("p").is_err()),
        ),
        refused("last opened", PROJECT, aborts("UPDATE ON projects"), |world| {
            projects(world, |projects| projects.update_last_opened("p").is_err())
        }),
        refused("group create, last place", "", "DROP TABLE project_groups", |world| {
            groups(world).create(&input(json!({ "name": "G" }))).is_err()
        }),
        refused("group create", "", aborts("INSERT ON project_groups"), |world| {
            groups(world).create(&input(json!({ "name": "G" }))).is_err()
        }),
        refused("group rename", GROUP, aborts("UPDATE ON project_groups"), |world| {
            groups(world).update("g", "H").is_err()
        }),
        refused(
            "group delete, its projects",
            "INSERT INTO project_groups (id, name, position) VALUES ('g', 'G', 0);
             INSERT INTO projects (id, name, path, last_opened, created_at, group_id)
               VALUES ('p', 'one', '/one', 't', 't', 'g')",
            aborts("UPDATE ON projects"),
            |world| groups(world).delete("g").is_err(),
        ),
        refused(
            "group delete, the others",
            "INSERT INTO project_groups (id, name, position) VALUES ('g', 'G', 0), ('h', 'H', 1)",
            aborts("UPDATE ON project_groups"),
            |world| groups(world).delete("g").is_err(),
        ),
        refused("host create", "", aborts("INSERT ON ssh_hosts"), |world| {
            let host = json!({ "name": "box", "destination": "dev@box" });
            hosts(world, |hosts| hosts.create(&input(host)).is_err())
        }),
        refused("host key", HOST, aborts("UPDATE ON ssh_hosts"), |world| {
            hosts(world, |hosts| hosts.set_key("h", Some("/key"), true).is_err())
        }),
        refused("host removal", HOST, aborts("UPDATE ON ssh_hosts"), |world| {
            hosts(world, |hosts| hosts.mark_removed("h").is_err())
        }),
        refused(
            "host delete, the other projects",
            "INSERT INTO ssh_hosts (id, name, destination, created_at)
               VALUES ('h', 'box', 'dev@box', 't');
             INSERT INTO projects (id, name, path, last_opened, created_at, remote_host_id, position)
               VALUES ('p', 'one', '/one', 't', 't', 'h', 0), ('q', 'two', '/two', 't', 't', NULL, 1)",
            aborts("UPDATE ON projects"),
            |world| hosts(world, |hosts| hosts.delete("h").is_err()),
        ),
        refused(
            "account back on the list",
            "INSERT INTO agent_accounts (id, agent, kind, position, created_at, hidden_at)
               VALUES ('a', 'claude', 'folder', 1, 't', 't');
             INSERT INTO removed_agent_accounts (id, agent, name, removed_at) VALUES ('a', 'claude', 'n', 't')",
            aborts("UPDATE ON agent_accounts"),
            |world| {
                AgentAccountRepository::new(&world.connection, &world.stamps)
                    .reveal("a")
                    .is_err()
            },
        ),
        refused(
            "account back on the list, its removal",
            "INSERT INTO agent_accounts (id, agent, kind, position, created_at, hidden_at)
               VALUES ('a', 'claude', 'folder', 1, 't', 't');
             INSERT INTO removed_agent_accounts (id, agent, name, removed_at) VALUES ('a', 'claude', 'n', 't')",
            aborts("DELETE ON removed_agent_accounts"),
            |world| {
                AgentAccountRepository::new(&world.connection, &world.stamps)
                    .reveal("a")
                    .is_err()
            },
        ),
    ]
}

fn refusals_of_tasks() -> Vec<Refused> {
    vec![
        refused("task create, number", "", aborts("INSERT ON project_meta"), |world| {
            new_task(world, json!({}))
        }),
        refused("task create, first move", "", aborts("INSERT ON task_moves"), |world| {
            new_task(world, json!({}))
        }),
        refused("task create, its links", "", aborts("UPDATE OF artifacts ON tasks"), |world| {
            new_task(world, json!({ "artifacts": [{ "url": "https://example.com/page" }] }))
        }),
        refused("dismissed links", TASK, "DROP TABLE tasks", |world| {
            tasks(world).get_dismissed_artifacts("a").is_err()
        }),
        refused("workflows on the board", TASK, "DROP TABLE tasks", |world| {
            tasks(world).list_workflow_memberships().is_err()
        }),
        refused(
            "release of all",
            "INSERT INTO tasks (id, title, swimlane_id, position, created_at, updated_at, workflow_id, workflow_project_id)
               SELECT 'a', 'a', id, 0, 't', 't', 'w', 'p' FROM swimlanes WHERE name = 'Planning'",
            aborts("UPDATE ON tasks"),
            |world| tasks(world).release_all_workflow_members().is_err(),
        ),
        refused(
            "release of one home",
            "INSERT INTO tasks (id, title, swimlane_id, position, created_at, updated_at, workflow_id, workflow_project_id)
               SELECT 'a', 'a', id, 0, 't', 't', 'w', 'p' FROM swimlanes WHERE name = 'Planning'",
            aborts("UPDATE ON tasks"),
            |world| tasks(world).release_members_of_home("p").is_err(),
        ),
        refused(
            "task move, the ones below",
            "INSERT INTO tasks (id, title, swimlane_id, position, display_id, created_at, updated_at)
               SELECT 'a', 'a', id, 0, 1, 't', 't' FROM swimlanes WHERE name = 'Planning';
             INSERT INTO tasks (id, title, swimlane_id, position, display_id, created_at, updated_at)
               SELECT 'b', 'b', id, 0, 2, 't', 't' FROM swimlanes WHERE name = 'To Do'",
            "CREATE TRIGGER fails BEFORE UPDATE ON tasks WHEN NEW.position > OLD.position
               BEGIN SELECT RAISE(ABORT, 'disk full'); END",
            |world| {
                let target = column_id(world, "To Do");
                let to = json!({ "taskId": "a", "targetSwimlaneId": target, "targetPosition": 0 });
                let by = json!({ "origin": "renderer" });
                tasks(world).move_to(&input(to), &input(by)).is_err()
            },
        ),
        refused("task back on the board", TASK, aborts("INSERT ON task_moves"), |world| {
            let column = column_id(world, "To Do");
            tasks(world).unarchive("a", &column, Number::ZERO).is_err()
        }),
        refused("archived page", TASK, "DROP TABLE task_issue_links", |world| {
            tasks(world)
                .list_archived_page(Number::new(10.0), Number::ZERO)
                .is_err()
        }),
        refused("finished tasks, the boards", TASK, "DROP TABLE swimlanes", finished_tasks),
        refused("finished tasks of one board", TASK, "DROP TABLE task_issue_links", finished_tasks),
        refused(
            "finished tasks, the count of a board",
            BOARD,
            "ALTER TABLE tasks RENAME COLUMN swimlane_id TO elsewhere",
            finished_tasks,
        ),
        refused(
            "finished tasks, the newest of a board",
            BOARD,
            "ALTER TABLE tasks RENAME COLUMN id TO elsewhere",
            finished_tasks,
        ),
        refused("finished tasks of two boards", BOARD, "DROP TABLE task_issue_links", finished_tasks),
    ]
}

fn refusals_of_the_board() -> Vec<Refused> {
    vec![
        refused(
            "action change",
            "INSERT INTO actions (id, name, type, config_json, created_at) VALUES ('a', 'A', 'kill_session', '{}', 't')",
            aborts("UPDATE ON actions"),
            |world| {
                let change = input(json!({ "id": "a", "name": "B" }));
                ActionRepository::new(&world.connection, &world.stamps)
                    .update(&change)
                    .is_err()
            },
        ),
        refused(
            "action delete, its moves",
            "INSERT INTO actions (id, name, type, config_json, created_at) VALUES ('a', 'A', 'kill_session', '{}', 't');
             INSERT INTO swimlane_transitions SELECT 't', '*', id, 'a', 0 FROM swimlanes WHERE name = 'Planning'",
            aborts("DELETE ON swimlane_transitions"),
            |world| {
                ActionRepository::new(&world.connection, &world.stamps)
                    .delete("a")
                    .is_err()
            },
        ),
        refused("actions of one move", "", "DROP TABLE swimlane_transitions", |world| {
            ActionRepository::new(&world.connection, &world.stamps)
                .get_transitions_for("x", "y")
                .is_err()
        }),
        refused(
            "actions of a move from any column",
            "INSERT INTO actions (id, name, type, config_json, created_at) VALUES ('a', 'A', 'kill_session', '{}', 't')",
            "INSERT INTO swimlane_transitions SELECT 't', '*', id, 'a', 'x' FROM swimlanes WHERE name = 'Planning'",
            |world| {
                let to = column_id(world, "Planning");
                ActionRepository::new(&world.connection, &world.stamps)
                    .get_transitions_for("x", &to)
                    .is_err()
            },
        ),
        refused("replaced workflows", "", "DROP TABLE workflows", |world| {
            workflows(world).list_supersessions().is_err()
        }),
        refused("new workflow", "", aborts("INSERT ON workflows"), |world| {
            workflows(world).create(&WorkflowCreateInput::default()).is_err()
        }),
        refused("workflow name", WORKFLOW, aborts("UPDATE ON workflows"), |world| {
            workflows(world).rename("w", "New").is_err()
        }),
        refused("what a workflow reads", WORKFLOW, aborts("UPDATE ON workflows"), |world| {
            workflows(world).add_agent_read_project("w", "p").is_err()
        }),
        refused("backlog create", "", aborts("INSERT ON backlog_tasks"), |world| {
            let task = input(json!({ "title": "t" }));
            BacklogRepository::new(&world.connection, &world.stamps)
                .create(task, &IssueLinkServers::default())
                .is_err()
        }),
        refused("backlog change", BACKLOG, aborts("UPDATE ON backlog_tasks"), |world| {
            let change = input(json!({ "id": "later", "title": "t" }));
            BacklogRepository::new(&world.connection, &world.stamps)
                .update(change)
                .is_err()
        }),
        refused(
            "column change",
            "",
            aborts("UPDATE ON swimlanes"),
            |world| {
                let id = column_id(world, "Planning");
                let change = input(json!({ "id": id, "color": "#000000" }));
                SwimlaneRepository::new(&world.connection, &world.stamps)
                    .update(change)
                    .is_err()
            },
        ),
        refused(
            "column automations",
            "INSERT INTO column_automations (id, swimlane_id, name, type, position, config_json, created_at, updated_at)
               SELECT 'c', id, 'n', 'notify', 0, '{}', 't', 't' FROM swimlanes WHERE name = 'Planning'",
            aborts("DELETE ON column_automations"),
            |world| {
                let column = column_id(world, "Planning");
                AutomationRepository::new(&world.connection, &world.stamps, &world.asked)
                    .replace_for_column(&column, &[])
                    .is_err()
            },
        ),
        refused("how often an automation ran", "", "DROP TABLE automation_runs", |world| {
            AutomationRunRepository::new(&world.connection, &world.stamps)
                .count_runs("c", "a")
                .is_err()
        }),
        refused(
            "issue link",
            TASK,
            aborts("INSERT ON task_issue_links"),
            |world| {
                let link = input(json!({
                    "url": "https://example.com/1", "tracker": "github", "issue_id": "1",
                    "display_id": "#1", "repository": null, "title": null
                }));
                IssueLinkRepository::new(&world.connection, &world.stamps)
                    .add(IssueLinkOwner::Task("a"), &[link])
                    .is_err()
            },
        ),
        refused("cached issues", "", "DROP TABLE remote_item_cache", |world| {
            RemoteItemCacheRepository::new(&world.connection)
                .prune_missing(ExternalSource::GithubIssues, "o/r", &[])
                .is_err()
        }),
        refused(
            "task link, the one there is",
            "",
            "DROP TABLE task_links",
            |world| {
                let link = TaskLinkInput {
                    workflow_id: "w".to_owned(),
                    blocker_project_id: "p".to_owned(),
                    blocker_task_id: "a".to_owned(),
                    blocked_project_id: "p".to_owned(),
                    blocked_task_id: "b".to_owned(),
                };
                TaskLinkRepository::new(&world.connection, &world.stamps)
                    .insert(link)
                    .is_err()
            },
        ),
        refused("links of a deleted project", "", "DROP TABLE task_links", |world| {
            TaskLinkRepository::new(&world.connection, &world.stamps)
                .delete_for_project("p")
                .is_err()
        }),
        refused("finished tasks", "", "DROP TABLE task_moves", |world| {
            TaskMoveRepository::new(&world.connection)
                .recent_finished_column_visits("d", Number::new(5.0))
                .is_err()
        }),
        refused(
            "columns of finished tasks",
            "INSERT INTO task_moves (id, task_id, to_swimlane_id, origin, at)
               VALUES ('m', 'a', 'd', 'renderer', '1')",
            "INSERT INTO task_moves (id, task_id, to_swimlane_id, origin, at)
               VALUES ('n', 'a', x'00', 'renderer', '2')",
            |world| {
                TaskMoveRepository::new(&world.connection)
                    .recent_finished_column_visits("d", Number::new(5.0))
                    .is_err()
            },
        ),
    ]
}

fn refusals_of_sessions_and_usage() -> Vec<Refused> {
    const SESSION: &str =
        "INSERT INTO sessions (id, task_id, session_type, command, cwd, started_at)
        VALUES ('s', 'a', 'claude', 'c', '/one', 't');";
    vec![
        refused(
            "typed message",
            SESSION,
            aborts("INSERT ON session_typed_messages"),
            |world| {
                SessionTypedMessageRepository::new(&world.connection, &world.stamps)
                    .record("s", "hello")
                    .is_err()
            },
        ),
        refused(
            "typed message, the oldest",
            "INSERT INTO sessions (id, task_id, session_type, command, cwd, started_at)
               VALUES ('s', 'a', 'claude', 'c', '/one', 't');
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 50)
               INSERT INTO session_typed_messages (id, session_id, text_hash, created_at)
               SELECT 'm' || i, 's', 'h' || i, '2000' FROM n",
            aborts("DELETE ON session_typed_messages"),
            |world| {
                SessionTypedMessageRepository::new(&world.connection, &world.stamps)
                    .record("s", "hello")
                    .is_err()
            },
        ),
        refused(
            "background calls",
            "",
            "INSERT INTO background_calls (id, job, agent, duration_ms, outcome, started_at)
               VALUES ('c', x'00', 'claude', 1, 'succeeded', '2026-01-01T00:00:00.000Z')",
            |world| {
                BackgroundCallRepository::new(&world.connection)
                    .list_groups(None, None, Number::new(3_600_000.0))
                    .is_err()
            },
        ),
        refused(
            "closed command terminal",
            "INSERT INTO command_terminal_history (agent_session_id, agent_name, cwd, started_at, updated_at)
               VALUES ('s', 'claude', '/one', 't', 't')",
            aborts("DELETE ON command_terminal_history"),
            |world| {
                CommandTerminalHistoryRepository::new(&world.connection, &world.stamps)
                    .mark_ended("s", None)
                    .is_err()
            },
        ),
        refused(
            "guide of a conversation",
            "",
            aborts("INSERT ON design_guide_deliveries"),
            |world| {
                DesignGuideDeliveryRepository::new(&world.connection, &world.stamps)
                    .record("c", "guide")
                    .is_err()
            },
        ),
        refused(
            "usage of a conversation",
            "",
            aborts("UPDATE ON usage_history"),
            |world| {
                let report = input(json!({
                    "sessionRecordId": "s", "sessionStartedAt": "t", "conversationId": "c",
                    "cumulativeCostUsd": 1, "totalInputTokens": 1, "totalOutputTokens": 1,
                    "toolCallCount": 0, "compactionCount": 0
                }));
                usage(world).record_session_usage(&report).is_err()
            },
        ),
        refused("usage by model", "", "DROP TABLE usage_history", |world| {
            usage(world)
                .list_usage_rollup(UsageWindow::default(), TurnWindow::default())
                .is_err()
        }),
        refused("usage of design agents", "", "DROP TABLE usage_history", |world| {
            usage(world)
                .list_design_agent_groups(UsageWindow::default(), TurnWindow::default())
                .is_err()
        }),
        refused("cost over time", "", "DROP TABLE usage_history", |world| {
            usage(world)
                .list_usage_cost_groups(UsageWindow::default(), Number::new(3_600_000.0))
                .is_err()
        }),
        refused("sessions counted", "", "DROP TABLE usage_history", |world| {
            usage(world)
                .count_sessions_represented(UsageWindow::default(), &["s".to_owned()])
                .is_err()
        }),
        refused("sessions summed", "", "DROP TABLE usage_history", |world| {
            usage(world)
                .sum_sessions_represented(UsageWindow::default(), &["s".to_owned()])
                .is_err()
        }),
    ]
}

/// A database that refuses one statement is an error for whoever asked, and no write is left half done.
#[test]
fn a_statement_that_the_database_refuses_is_an_error_and_leaves_nothing_behind() {
    let of = |kind, refusals: Vec<Refused>| refusals.into_iter().map(move |one| (kind, one));
    let all = of(Global, refusals_of_the_global_database())
        .chain(of(Project, refusals_of_tasks()))
        .chain(of(Project, refusals_of_the_board()))
        .chain(of(Project, refusals_of_sessions_and_usage()));
    for (kind, one) in all {
        let fine = prepared(kind, one.rows);
        assert!(!(one.call)(&fine), "{} fails with no fault", one.name);
        let world = prepared(kind, one.rows);
        world.connection.execute_batch(&one.fails).unwrap();
        let before = everything(&world.connection);
        assert!((one.call)(&world), "{}", one.name);
        assert_eq!(everything(&world.connection), before, "{}", one.name);
    }
}

fn prepared(kind: DatabaseKind, rows: &str) -> World {
    let world = World::new(kind);
    // A row here may name a task or a session that the case has no use for.
    world
        .connection
        .execute_batch("PRAGMA foreign_keys = OFF")
        .unwrap();
    world.connection.execute_batch(rows).unwrap();
    world
}

/// The original deletes the moves and then the action, in no transaction. An action whose own delete fails stays,
/// and no move runs it any more.
#[test]
fn an_action_that_cannot_be_deleted_has_lost_its_moves_and_stays() {
    let world = World::new(Project);
    world
        .connection
        .execute_batch(
            "INSERT INTO actions (id, name, type, config_json, created_at)
               VALUES ('a', 'A', 'kill_session', '{}', 't');
             INSERT INTO swimlane_transitions
               SELECT 't', '*', id, 'a', 0 FROM swimlanes WHERE name = 'Planning'",
        )
        .unwrap();
    refuse(&world.connection, "DELETE ON actions");
    let actions = ActionRepository::new(&world.connection, &world.stamps);
    assert!(actions.delete("a").is_err());
    assert_eq!(actions.list().unwrap().len(), 1);
    assert!(actions.list_transitions().unwrap().is_empty());
}

/// A row that is written and then cannot be read back is an error, not an old answer.
#[test]
fn a_change_whose_row_cannot_be_read_back_is_an_error() {
    let world = World::new(Global);
    for sql in [PROJECT, GROUP] {
        world.connection.execute_batch(sql).unwrap();
    }
    let rename = || projects(&world, |projects| projects.rename("p", "two").is_err());
    assert!(!rename());
    assert!(groups(&world).update("g", "H").is_ok());
    for sql in [
        "CREATE TRIGGER spoils AFTER UPDATE OF name ON projects
           BEGIN UPDATE projects SET position = 'x' WHERE id = NEW.id; END",
        "CREATE TRIGGER spoils_group AFTER UPDATE OF name ON project_groups
           BEGIN UPDATE project_groups SET position = 'x' WHERE id = NEW.id; END",
    ] {
        world.connection.execute_batch(sql).unwrap();
    }
    assert!(rename());
    assert!(groups(&world).update("g", "H").is_err());
}
