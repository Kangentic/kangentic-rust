//! What the tools ask of the app's own services while agents run: the order of a column with a limit, an automation
//! that is run again, the report of a task, and the work that a delete would end.
//!
//! The expected answers are those of `column-task-order.ts`, `automation-commands.ts`, `task-report-commands.ts` and
//! `running-work-guard.ts` of 0.74.0.

use super::tools::{Caller, session_of};
use super::*;

fn git(folder: &Path, words: &[&str]) {
    let mut command = Command::new("git");
    command.arg("-C").arg(folder);
    command.args([
        "-c",
        "user.name=test",
        "-c",
        "user.email=test@example.invalid",
    ]);
    assert!(command.args(words).status().unwrap().success(), "{words:?}");
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn the_tools_read_and_run_what_the_app_has_of_its_tasks() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.send::<projects::GetCurrent>(json!({})).await.unwrap();
    let folder = Path::new(&project.path);
    let owner = Caller::of(folder, None).await;

    // One agent at a time: the first task has it, and the second waits for it.
    let limit = json!({ "column": "Executing", "maxAgents": 1 });
    owner.does("kangentic_update_column", limit).await;
    let holder = core.working_task().await;
    let conversations = core.folder.path().join("home/.claude/projects/w");
    until("the agent has a conversation", LIMIT, || {
        conversations.exists()
    })
    .await;
    let waiting = core.working_task().await;

    // The one that waits is asked to be first, and the board keeps the one at work on top.
    let asked = json!({ "column": "Executing", "taskIds": [waiting.id, holder.id] });
    let reordered = owner.does("kangentic_reorder_tasks", asked).await;
    let shown = format!(
        "New order: #{}, #{}.",
        holder.display_id, waiting.display_id
    );
    assert!(reordered.contains(&shown), "{reordered}");

    let row = json!({
        "name": "Say it", "type": "send_message", "on": "enter", "message": "Oil the hinge of {{title}}",
    });
    let rows = json!({ "column": "Executing", "automations": [row] });
    owner.does("kangentic_set_automations", rows).await;
    let asked = json!({ "column": "Executing", "automation": "Say it", "task": holder.id });
    let ran = owner.does("kangentic_run_automation", asked).await;
    assert!(ran.starts_with("Ran \"Say it\" (Executing)"), "{ran}");
    until("the agent has the row's message", LIMIT, || {
        core.has_read("Oil the hinge of Fix the door")
    })
    .await;

    let asked = json!({ "taskId": holder.id });
    let report = owner.does("kangentic_get_task_report", asked.clone()).await;
    let report: Value = serde_json::from_str(&report).unwrap();
    assert_eq!(report["route"][0]["name"], json!("Executing"), "{report}");

    // A task with no agent, whose worktree has one commit that its base does not have.
    let input =
        json!({ "title": "The lid", "description": "", "swimlane_id": core.column("To Do").await });
    let lid = core
        .send::<tasks::Create>(json!({ "input": input, "projectId": null }))
        .await;
    start_repository(&project.path);
    git(folder, &["branch", "release"]);
    let worktree = folder.join(".kangentic/worktrees/lid");
    let path = worktree.to_str().unwrap();
    git(
        folder,
        &["worktree", "add", "-q", "-b", "task/lid", path, "main"],
    );
    fs::write(worktree.join("lid.txt"), "round\n").unwrap();
    git(&worktree, &["add", "lid.txt"]);
    git(&worktree, &["commit", "-q", "-m", "a lid"]);
    // The base is the project's own setting, which is read for the folder of the project.
    let base = json!({ "git": { "defaultBaseBranch": "release" } });
    let settings = json!({ "projectPath": project.path, "overrides": base });
    core.send::<config::SetProjectOverridesByPath>(settings)
        .await;
    let file = core
        .folder
        .path()
        .join(format!("data/projects/{}.db", project.id));
    let database = Connection::open(file).unwrap();
    let sql = "UPDATE tasks SET worktree_path = ?1, branch_name = 'task/lid', base_branch = NULL, \
               resolved_base_branch = NULL WHERE id = ?2";
    database.execute(sql, [path, lid.id.as_str()]).unwrap();

    let agent = Caller::of(folder, Some(&session_of(&core, &project.id, &holder))).await;
    let delete = json!({ "taskId": lid.id });
    let refused = agent.call("kangentic_delete_task", delete).await;
    let refused = refused.unwrap_err();
    assert!(
        refused.contains("1 commit on task/lid not on release"),
        "{refused}"
    );
    assert!(!refused.contains("a live agent"), "{refused}");

    // What the database says when it cannot be read reaches the one who asked.
    database
        .execute_batch("DROP TABLE session_activity_intervals")
        .unwrap();
    let refused = owner.call("kangentic_get_task_report", asked).await;
    let refused = refused.unwrap_err();
    assert!(refused.contains("session_activity_intervals"), "{refused}");
    core.finish_run().await;
}
