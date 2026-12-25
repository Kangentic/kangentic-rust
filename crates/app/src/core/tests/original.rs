//! Where the desk has to answer as the original does: another project than the open one, the files of the board,
//! and what is left when a part of the work fails.

use kangentic_shared_types::{
    AutomationWriteInput, BoardProfile, GitResolveRefFailure, GitResolveRefResult, Project,
    ProjectCreateInput,
};

use super::*;
use crate::core::pushes::Pushes;

/// The least the page sends for one automation.
fn automation(name: &str, filter: Value) -> Value {
    json!({ "name": name, "type": "send_message", "trigger": "enter", "enabled": true,
        "config": { "message": "go" }, "final_line": null, "text_match_source": "agent", "filter": filter })
}

impl Desktop {
    /// Another project of the test folder, which nobody opened.
    async fn other_project(&self) -> Project {
        let folder = self.guard.test_projects_dir().join("other");
        std::fs::create_dir_all(&folder).unwrap();
        let current = self.project_path().await;
        let path = Path::new(&current).with_file_name("other");
        let input = json!({ "name": "Other", "path": path.display().to_string() });
        let input: ProjectCreateInput = serde_json::from_value(input).unwrap();
        let make = move |desk: &Desk| desk.projects(|projects| projects.create(&input));
        self.desk.ask(make).await.unwrap()
    }

    /// Runs SQL on the database of the open project.
    async fn sql(&self, sql: &'static str) {
        let run = move |desk: &Desk| {
            desk.project(None)?.database().execute_batch(sql).unwrap();
            Ok(())
        };
        self.desk.ask(run).await.unwrap();
    }

    async fn item(&self, input: Value) -> kangentic_shared_types::BacklogTask {
        let asked = json!({ "input": input });
        self.ask(backlog::create, asked).await.unwrap()
    }

    async fn items(&self) -> Vec<kangentic_shared_types::BacklogTask> {
        self.ask(backlog::list, json!({})).await.unwrap()
    }

    async fn team_file(&self) -> std::path::PathBuf {
        Path::new(&self.project_path().await).join("kangentic.json")
    }

    /// What a window hears, until `is_last` says it was the last of it.
    async fn heard(
        &self,
        work: impl Future<Output = ()>,
        is_last: impl Fn(&SentPush) -> bool,
    ) -> Vec<SentPush> {
        let claim = claim(&self.guard, Role::Core).unwrap();
        let hears = async {
            let window = Window::connect(&self.guard, Role::Core).await.unwrap();
            let mut follower = window.follow::<AppPushes>().await.unwrap();
            assert!(matches!(follower.next().await.unwrap(), Update::Whole { .. }));
            work.await;
            let mut heard = Vec::new();
            loop {
                let Update::Change { change, .. } = follower.next().await.unwrap() else {
                    panic!("nothing was missed");
                };
                let is_done = is_last(&change);
                heard.push(change);
                if is_done {
                    break heard;
                }
            }
        };
        tokio::select! {
            ended = serve(claim, &self.desk, "this build".to_owned()) => panic!("the core ended: {ended:?}"),
            heard = tokio::time::timeout(Duration::from_secs(10), hears) => heard.unwrap(),
        }
    }
}

/// Waits until a file has a text, because the board's file is written half a second after a change.
async fn until_written(file: &Path, text: &str) -> Value {
    let written = async {
        loop {
            let there = std::fs::read_to_string(file).unwrap_or_default();
            if there.contains(text) {
                break serde_json::from_str(&there).unwrap();
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(10), written)
        .await
        .unwrap()
}

#[tokio::test]
async fn work_that_panics_fails_alone() {
    let desktop = start();
    let broken = desktop.desk.ask(|_| -> Result<()> { panic!("on purpose") }).await;
    assert!(broken.unwrap_err().message.contains("its log says why"));
    let later = |desk: &Desk| {
        desk.after_the_answer(|_| panic!("on purpose"));
        Ok(())
    };
    desktop.desk.ask(later).await.unwrap();
    desktop.create("still here", "To Do").await;
    assert_eq!(desktop.titles("To Do").await, ["still here"]);
}

#[tokio::test]
async fn a_failed_write_is_told_only_when_a_window_is_there() {
    assert!(!Pushes::default().write_failed("the disk is full"));
    let desktop = start();
    let pushes = desktop.desk.pushes.clone();
    let tell = async { assert!(pushes.write_failed("the disk is full")) };
    let heard = desktop.heard(tell, |_| true).await;
    let told: config::OnWriteFailed = heard[0].read().unwrap();
    assert_eq!(told.message, "the disk is full");
}

#[tokio::test]
async fn the_boards_file_has_the_projects_own_names_of_priorities() {
    let desktop = start();
    let levels = ["Someday", "Soon", "Today"].map(|label| json!({ "label": label, "color": "#fff" }));
    let patch = json!({ "config": { "backlog": { "priorities": levels } } });
    desktop.ask(settings::set, patch).await.unwrap();
    let column = desktop.column("Planning").await;
    let filter =
        json!({ "priorities": { "with": [1], "without": [] }, "labels": { "with": [], "without": [] } });
    let rows = [automation("Say it", filter)];
    let asked = json!({ "swimlaneId": column, "rows": rows, "projectId": null });
    let saved = desktop.ask(columns::replace_automations, asked).await.unwrap();
    assert_eq!(saved.len(), 1);
    let file = desktop.team_file().await;
    let written = until_written(&file, "Say it").await.to_string();
    assert!(written.contains("\"Soon\""), "{written}");

    // Read back, the name is the same level.
    let id = desktop
        .ask(projects::current, json!({}))
        .await
        .unwrap()
        .unwrap()
        .id;
    let warnings = desktop.ask(settings::apply, json!({ "projectId": id })).await;
    assert_eq!(warnings.unwrap(), Vec::<String>::new());
    let all = desktop
        .ask(columns::list_automations, json!({ "projectId": null }))
        .await
        .unwrap();
    let row = all.iter().find(|row| row.name == "Say it").unwrap();
    let priorities = &row.filter.as_ref().unwrap().priorities.with;
    assert_eq!(*priorities, [Number::new(1.0)]);
}

#[tokio::test]
async fn a_typed_base_is_checked_before_the_project_is() {
    let desktop = start();
    let long = "é".repeat(1024);
    let cases = [
        ("", GitResolveRefFailure::Empty, "Type a branch, tag or commit."),
        (
            " \u{feff}\n",
            GitResolveRefFailure::Empty,
            "Type a branch, tag or commit.",
        ),
        (
            &format!("{long}é"),
            GitResolveRefFailure::NotABase,
            "Not a branch, tag or commit SHA.",
        ),
        (
            &long,
            GitResolveRefFailure::NotARepo,
            "This project is not a git repository.",
        ),
    ];
    for (typed, expected, text) in cases {
        for project in [json!(null), json!(""), json!("nobody")] {
            let asked = json!({ "ref": typed, "projectId": project, "options": null });
            let answer = desktop.ask(projects::resolve_ref, asked).await.unwrap();
            let GitResolveRefResult::Failed { reason, error, .. } = answer else {
                panic!("the project has no git: {answer:?}");
            };
            assert_eq!((reason, error.as_str()), (expected, text));
        }
    }
}

#[tokio::test]
async fn another_project_is_answered_from_its_own_board() {
    let desktop = start();
    desktop.create("here", "To Do").await;
    let other = desktop.other_project().await;
    let lanes = json!({ "projectId": other.id });
    let lanes = desktop.ask(columns::list, lanes).await.unwrap();
    let (todo, planning) = (&lanes[0], &lanes[1]);
    assert_ne!(todo.id, desktop.columns().await[0].id);

    let input = json!({ "title": "there", "description": "", "swimlane_id": todo.id });
    let asked = json!({ "input": input, "projectId": other.id });
    let there = desktop.ask(tasks::create, asked).await.unwrap();
    assert_eq!(desktop.titles("To Do").await, ["here"]);
    let input = json!({ "taskId": there.id, "targetSwimlaneId": planning.id });
    let asked = json!({ "input": input, "projectId": other.id });
    desktop.ask(tasks::move_to, asked).await.unwrap();

    // Its automations go into its own file at once, and not into the one of the open project.
    let rows = [automation("Say it there", Value::Null)];
    let asked = json!({ "swimlaneId": planning.id, "rows": rows, "projectId": other.id });
    desktop.ask(columns::replace_automations, asked).await.unwrap();
    until_written(&Path::new(&other.path).join("kangentic.json"), "Say it there").await;
    let own = std::fs::read_to_string(desktop.team_file().await).unwrap();
    assert!(!own.contains("Say it there"));
    let asked = json!({ "projectId": other.id });
    let listed = desktop.ask(columns::list_automations, asked).await.unwrap();
    assert!(listed.iter().any(|row| row.name == "Say it there"));
    let asked = json!({ "taskId": there.id, "projectId": other.id });
    let runs = desktop.ask(columns::automation_runs, asked).await.unwrap();
    assert!(runs.is_empty());

    let input = json!({ "id": there.id, "title": "still there" });
    let asked = json!({ "input": input, "projectId": other.id });
    let changed = desktop.ask(tasks::update, asked).await.unwrap();
    assert_eq!(
        (changed.title.as_str(), &changed.swimlane_id),
        ("still there", &planning.id)
    );
    let asked = json!({ "id": there.id, "projectId": other.id });
    desktop.ask(tasks::delete, asked).await.unwrap();
    assert_eq!(desktop.titles("To Do").await, ["here"]);
    desktop.desk.finish().await;
    assert_eq!(open_databases(&desktop.guard), Vec::<String>::new());
}

#[tokio::test]
async fn a_project_whose_database_does_not_open_is_the_open_one_all_the_same() {
    let desktop = start();
    let other = desktop.other_project().await;
    let databases = desktop.guard.data_dir().join("projects");
    std::fs::write(
        databases.join(format!("{}.db", other.id)),
        "no database ".repeat(400),
    )
    .unwrap();
    desktop
        .ask(projects::open, json!({ "id": other.id }))
        .await
        .unwrap();
    let current = desktop.ask(projects::current, json!({})).await.unwrap();
    assert_eq!(current.unwrap().id, other.id);
    let lanes = desktop.ask(columns::list, json!({ "projectId": null })).await;
    assert!(lanes.unwrap_err().message.contains("not a database"));
    let listed = desktop.ask(projects::list, json!({})).await.unwrap();
    assert_eq!(listed.len(), 2, "the desk goes on");
}

#[tokio::test]
async fn an_empty_project_id_is_the_open_project_but_for_its_automations() {
    let desktop = start();
    let empty = json!({ "projectId": "" });
    let lanes = desktop.ask(columns::list, empty.clone()).await.unwrap();
    assert_eq!(lanes, desktop.columns().await);
    let refused = desktop.ask(columns::list_automations, empty).await;
    assert_eq!(refused.unwrap_err().message, "No project is currently open");
}

#[tokio::test]
async fn a_deleted_column_leaves_the_boards_files_too() {
    let desktop = start();
    let made = json!({ "input": { "name": "Checking" }, "projectId": null });
    let made = desktop.ask(columns::create, made).await.unwrap();
    let kept = desktop.column("Planning").await;
    let file = desktop.team_file().await;
    until_written(&file, "Checking").await;
    let columns = json!({ &made.id: { "auto_spawn": false }, &kept: { "auto_spawn": false } });
    let profile = json!({ "id": "p", "name": "Quick", "columns": columns });
    let asked = json!({ "profiles": [profile], "projectId": null });
    desktop.ask(settings::set_profiles, asked).await.unwrap();
    let local = file.with_file_name("kangentic.local.json");
    let own = json!({ "version": 1, "columns": [{ "id": made.id, "name": "Checking", "color": "#fff" }] });
    std::fs::write(&local, own.to_string()).unwrap();

    let asked = json!({ "id": made.id, "projectId": null });
    desktop.ask(columns::delete, asked).await.unwrap();
    let local = std::fs::read_to_string(&local).unwrap_or_default();
    assert!(!local.contains(&made.id), "{local}");
    let asked = json!({ "projectId": null });
    let profiles = desktop.ask(settings::profiles, asked).await.unwrap();
    assert_eq!(profiles[0].columns.keys().collect::<Vec<_>>(), [&kept]);
}

#[tokio::test]
async fn a_profile_the_page_cannot_show_outlives_a_change_of_the_others() {
    let desktop = start();
    let file = desktop.team_file().await;
    let mut team: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    let odd = json!({ "id": "odd", "name": 7, "columns": {} });
    team["profiles"] = json!([odd, { "id": "p", "name": "Quick", "columns": {} }]);
    std::fs::write(&file, team.to_string()).unwrap();
    let all = json!({ "projectId": null });
    let shown = desktop.ask(settings::profiles, all.clone()).await.unwrap();
    let names: Vec<&str> = shown.iter().map(|profile| profile.name.as_str()).collect();
    assert_eq!(names, ["Quick"]);

    let renamed = BoardProfile {
        name: "Quicker".to_owned(),
        ..shown[0].clone()
    };
    let asked = json!({ "profiles": [renamed], "projectId": null });
    desktop.ask(settings::set_profiles, asked).await.unwrap();
    let written: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    let profiles = written["profiles"].as_array().unwrap();
    assert_eq!(profiles.len(), 2, "{profiles:?}");
    assert_eq!(profiles[0]["name"], "Quicker");
    assert_eq!(profiles[1], odd);
}

#[tokio::test]
async fn a_change_of_the_boards_file_is_told_to_the_windows() {
    let desktop = start();
    let file = desktop.team_file().await;
    let mut team: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    team["columns"][1]["name"] = json!("Thinking");
    let edit = async {
        // The first start wrote the file, and a change in the second after its own write is not told, as in the
        // original (`isWritingBack`).
        tokio::time::sleep(Duration::from_millis(1500)).await;
        std::fs::write(&file, team.to_string()).unwrap();
    };
    let is_told = |push: &SentPush| push.read::<board_config::OnChanged>().is_some();
    let heard = desktop.heard(edit, is_told).await;
    let told: board_config::OnChanged = heard.last().unwrap().read().unwrap();
    let current = desktop.ask(projects::current, json!({})).await.unwrap();
    assert_eq!(told.project_id, current.unwrap().id);
}

#[tokio::test]
async fn a_boards_file_that_cannot_be_read_is_left_alone_and_told() {
    let desktop = start();
    let file = desktop.team_file().await;
    let id = desktop
        .ask(projects::current, json!({}))
        .await
        .unwrap()
        .unwrap()
        .id;
    desktop.desk.finish().await;
    std::fs::write(&file, "{ \"version\": 1, \"columns\": [").unwrap();
    let again = DeskThread::start(&desktop.guard, Handle::current()).unwrap();
    let asked = message(json!({ "projectId": id }));
    let warnings = again.ask(move |desk| settings::last_warnings(desk, asked));
    assert_eq!(warnings.await.unwrap().len(), 1);
    let asked = message(json!({ "projectId": null }));
    let lanes = again.ask(move |desk| columns::list(desk, asked)).await;
    assert_eq!(lanes.unwrap().len(), 7, "the board opens as it was");
    again.finish().await;
    let left = std::fs::read_to_string(&file).unwrap();
    assert_eq!(left, "{ \"version\": 1, \"columns\": [");
}

#[tokio::test]
async fn a_bulk_delete_goes_on_after_a_task_that_stays() {
    let desktop = start();
    let mut ids = Vec::new();
    for title in ["one", "stuck", "three"] {
        ids.push(desktop.create(title, "To Do").await.id);
    }
    desktop
        .sql(
            "CREATE TRIGGER stuck BEFORE DELETE ON tasks WHEN OLD.title = 'stuck'
             BEGIN SELECT RAISE(ABORT, 'it is stuck'); END",
        )
        .await;
    let asked: task_messages::BulkDelete = message(json!({ "ids": ids, "projectId": null }));
    let (stuck, desk) = (ids[1].clone(), &desktop.desk);
    let delete = async move {
        let done = desk.ask(move |desk| tasks::bulk_delete(desk, &asked)).await;
        let done = done.unwrap();
        assert_eq!(done.deleted, Number::new(2.0));
        assert_eq!(done.failures.len(), 1);
        assert_eq!(done.failures[0].id, stuck);
        assert!(done.failures[0].error.contains("it is stuck"));
    };
    let progress = |push: &SentPush| {
        let push: task_messages::OnBulkDeleteProgress = push.read().unwrap();
        (push.progress.completed.get(), push.progress.failures.len())
    };
    let heard = desktop.heard(delete, |push| progress(push).0 >= 3.0).await;
    assert_eq!(progress(&heard[0]), (0.0, 0));
    assert_eq!(progress(heard.last().unwrap()), (3.0, 1));
    assert_eq!(desktop.titles("To Do").await, ["stuck"]);
}

#[tokio::test]
async fn an_item_whose_file_cannot_be_copied_stays_where_it_is() {
    let desktop = start();
    let pending = json!([{ "filename": "a.txt", "data": "YWJj", "media_type": "text/plain" }]);
    let item = desktop
        .item(json!({ "title": "later", "pendingAttachments": pending }))
        .await;
    let column = desktop.column("To Do").await;
    let promote = json!({ "input": { "backlogTaskIds": [item.id], "targetSwimlaneId": column } });
    desktop
        .sql(
            "CREATE TRIGGER full BEFORE INSERT ON task_attachments
             BEGIN SELECT RAISE(ABORT, 'no room'); END",
        )
        .await;
    let refused = desktop.ask(backlog::promote, promote.clone()).await;
    assert!(refused.unwrap_err().message.contains("no room"));
    assert!(desktop.titles("To Do").await.is_empty());
    assert_eq!(desktop.items().await[0].attachment_count, Number::new(1.0));
    desktop.sql("DROP TRIGGER full").await;
    let promoted = desktop.ask(backlog::promote, promote).await.unwrap();

    // The same on the way back.
    desktop
        .sql(
            "CREATE TRIGGER full BEFORE INSERT ON backlog_attachments
             BEGIN SELECT RAISE(ABORT, 'no room'); END",
        )
        .await;
    let demote = json!({ "input": { "taskId": promoted[0].id }, "projectId": null });
    let work = |desk: &Desk, asked| backlog::demote(desk, &asked);
    let refused = desktop.ask(work, demote.clone()).await;
    assert!(refused.unwrap_err().message.contains("no room"));
    assert!(desktop.items().await.is_empty());
    assert_eq!(desktop.titles("To Do").await, ["later"]);
    desktop.sql("DROP TRIGGER full").await;

    // A file somebody deleted has nothing left to lose, so the task goes without it.
    let files = json!({ "taskId": promoted[0].id });
    let files = desktop.ask(columns::list_attachments, files).await.unwrap();
    std::fs::remove_file(&files[0].file_path).unwrap();
    let back = desktop.ask(work, demote).await.unwrap();
    assert_eq!(
        (back.title.as_str(), back.attachment_count),
        ("later", Number::ZERO)
    );
    assert!(desktop.titles("To Do").await.is_empty());
}

#[tokio::test]
async fn a_file_with_a_comma_in_its_type_is_copied_whole() {
    let desktop = start();
    let pending = json!([{ "filename": "a", "data": "YWJj", "media_type": "text/plain;note=\"a,b\"" }]);
    let item = desktop
        .item(json!({ "title": "later", "pendingAttachments": pending }))
        .await;
    let column = desktop.column("To Do").await;
    let asked = json!({ "input": { "backlogTaskIds": [item.id], "targetSwimlaneId": column } });
    let promoted = desktop.ask(backlog::promote, asked).await.unwrap();
    let asked = json!({ "taskId": promoted[0].id });
    let files = desktop.ask(columns::list_attachments, asked).await.unwrap();
    assert_eq!(std::fs::read_to_string(&files[0].file_path).unwrap(), "abc");
}

#[tokio::test]
async fn new_priority_levels_reach_the_filters_or_nothing() {
    let desktop = start();
    let item = desktop.item(json!({ "title": "later", "priority": 4 })).await;
    let column = desktop.column("Planning").await;
    let filter =
        json!({ "priorities": { "with": [4], "without": [] }, "labels": { "with": [], "without": [] } });
    let rows = [automation("Say it", filter)];
    let asked = json!({ "swimlaneId": column, "rows": rows, "projectId": null });
    desktop.ask(columns::replace_automations, asked).await.unwrap();
    let input = json!({ "title": "now", "description": "", "swimlane_id": column, "priority": 4 });
    let asked = json!({ "input": input, "projectId": null });
    desktop.ask(tasks::create, asked).await.unwrap();

    let mapping = json!({ "mapping": { "4": 3 } });
    desktop
        .sql(
            "CREATE TRIGGER shut BEFORE UPDATE OF priority ON tasks
             BEGIN SELECT RAISE(ABORT, 'shut'); END",
        )
        .await;
    let refused = desktop.ask(backlog::remap_priorities, mapping.clone()).await;
    assert!(refused.unwrap_err().message.contains("shut"));
    assert_eq!(desktop.items().await[0].priority, item.priority);
    desktop.sql("DROP TRIGGER shut").await;
    let changed = desktop.ask(backlog::remap_priorities, mapping).await;
    assert_eq!(changed.unwrap(), Number::new(2.0));
    let all = desktop
        .ask(columns::list_automations, json!({ "projectId": null }))
        .await
        .unwrap();
    let row = all.iter().find(|row| row.name == "Say it").unwrap();
    let priorities = &row.filter.as_ref().unwrap().priorities.with;
    assert_eq!(*priorities, [Number::new(3.0)]);
}

#[tokio::test]
async fn labels_change_on_both_sides_and_items_keep_their_order() {
    let desktop = start();
    let one = desktop.item(json!({ "title": "one", "labels": ["old"] })).await;
    let two = desktop.item(json!({ "title": "two" })).await;
    let column = desktop.column("To Do").await;
    let input =
        json!({ "title": "now", "description": "", "swimlane_id": column, "labels": ["old", "kept"] });
    let asked = json!({ "input": input, "projectId": null });
    desktop.ask(tasks::create, asked).await.unwrap();
    let names = json!({ "oldName": "old", "newName": "new" });
    let renamed = desktop.ask(backlog::rename_label, names).await.unwrap();
    assert_eq!(renamed, Number::new(2.0));
    let deleted = desktop.ask(backlog::delete_label, json!({ "name": "new" })).await;
    assert_eq!(deleted.unwrap(), Number::new(2.0));
    assert!(desktop.items().await.iter().all(|item| item.labels.is_empty()));
    let cards = desktop.ask(tasks::list, json!({ "swimlaneId": column })).await;
    assert_eq!(cards.unwrap()[0].labels, ["kept"]);

    for ids in [[&two.id, &one.id], [&one.id, &two.id]] {
        let asked = json!({ "ids": ids, "movedId": ids[0] });
        desktop.ask(backlog::reorder, asked).await.unwrap();
        let listed = desktop.items().await;
        let order: Vec<&String> = listed.iter().map(|item| &item.id).collect();
        assert_eq!(order, ids);
    }
}

#[tokio::test]
async fn a_view_and_a_link_keep_only_what_a_person_says() {
    let desktop = start();
    let one = desktop.create("one", "To Do").await;
    for state in [json!({ "changesOpen": true }), json!(null)] {
        let asked = json!({ "taskId": one.id, "state": state, "projectId": null });
        desktop.ask(tasks::set_detail_view_state, asked).await.unwrap();
        let listed = desktop.ask(tasks::list, json!({ "swimlaneId": null })).await;
        let kept = listed.unwrap()[0].detail_view_state.clone();
        let kept: Value = kept.map_or(Value::Null, |kept| serde_json::from_str(&kept).unwrap());
        assert_eq!(kept, state);
    }

    let link = json!({ "url": "https://example.com/a", "name": "Mine", "name_from": "title",
        "account_id": "somebody" });
    let input = json!({ "title": "two", "description": "", "swimlane_id": one.swimlane_id,
        "artifacts": [link] });
    let asked = json!({ "input": input, "projectId": null });
    let two = desktop.ask(tasks::create, asked).await.unwrap();
    let kept = serde_json::to_value(&two.artifacts[0]).unwrap();
    assert_eq!(kept["name"], "Mine");
    assert!(
        kept["name_from"].is_null() && kept["account_id"].is_null(),
        "{kept}"
    );
}

#[tokio::test]
async fn prompts_and_the_stop_script_are_kept_in_the_boards_file() {
    let desktop = start();
    let path = desktop.project_path().await;
    let prompt = json!({ "id": "p", "name": "Say it", "body": "Say it well.", "icon": "code" });
    let change = json!({ "kind": "create", "prompt": prompt, "scope": "team" });
    let asked = json!({ "projectPath": path, "change": change });
    let made = desktop.ask(settings::change_prompts, asked).await.unwrap();
    assert_eq!(serde_json::to_value(made).unwrap()["ok"], json!(true));
    let read = json!({ "projectPath": path });
    let kept = desktop.ask(settings::prompts, read).await.unwrap();
    assert_eq!(serde_json::to_value(kept).unwrap()["team"][0]["name"], "Say it");
    let refused = json!({ "projectPath": "/x" });
    let refused = desktop.ask(settings::prompts, refused).await;
    assert_eq!(refused.unwrap_err().message, "Unknown project path");

    let current = desktop.ask(projects::current, json!({})).await.unwrap().unwrap();
    let asked = json!({ "projectId": current.id, "script": "echo stop" });
    desktop.ask(settings::set_stop_script, asked).await.unwrap();
    until_written(&desktop.team_file().await, "echo stop").await;
    let asked = json!({ "projectId": "other", "script": "echo stop" });
    let refused = desktop.ask(settings::set_stop_script, asked).await;
    assert_eq!(refused.unwrap_err().message, "Unknown project");

    // The file can be made again from the board.
    std::fs::remove_file(desktop.team_file().await).unwrap();
    assert!(!desktop.ask(settings::exists, json!({})).await.unwrap());
    desktop.ask(settings::export, json!({})).await.unwrap();
    assert!(desktop.ask(settings::exists, json!({})).await.unwrap());
}

#[tokio::test]
async fn a_setting_a_closing_window_sends_is_kept() {
    let desktop = start();
    let patch = json!({ "config": { "theme": "light" } });
    desktop.ask(settings::set_sync, patch).await.unwrap();
    let kept = desktop.ask(settings::get_global, json!({})).await.unwrap();
    assert_eq!(serde_json::to_value(kept).unwrap()["theme"], json!("light"));
}

/// The rows of the page are what the tests above send.
#[test]
fn an_automation_of_these_tests_is_one_the_page_can_send() {
    let row = automation("Say it", Value::Null);
    assert!(serde_json::from_value::<AutomationWriteInput>(row).is_ok());
}
