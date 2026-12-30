//! The Agent Monitor, the processes a finished task left and the window of a task's details, asked of the running core.
//! What is expected is what the original's handlers do in an app with no agent.

use kangentic_artifact_viewer::bridge::messages::{
    analytics, board_config, leftover_processes, monitor, notifications, task_detail_ownership,
    workflows,
};
use kangentic_shared_types::{LeftoverStopOutcome, TaskDetailDestination, TaskDetailHost};

use super::*;

#[tokio::test]
async fn the_monitor_has_no_rows_without_agents_and_hears_of_a_change_on_a_board() {
    let desktop = start();
    let shown = desktop
        .send::<monitor::GetSnapshot>(json!({}))
        .await
        .unwrap();
    assert!(shown.rows.is_empty() && shown.generated_at.ends_with('Z'));

    // Nobody hears of a change before a page shows the monitor, nor after it left.
    let is_changed = |push: &SentPush| push.read::<monitor::OnChanged>().is_some();
    let show = async {
        assert!(
            desktop
                .send::<monitor::Subscribe>(json!({}))
                .await
                .unwrap()
                .rows
                .is_empty()
        );
        desktop.create("new", "To Do").await;
    };
    let heard = desktop.heard(show, is_changed).await;
    let told: monitor::OnChanged = heard.last().unwrap().read().unwrap();
    assert!(told.snapshot.rows.is_empty());
    let plans = async {
        let asked = json!({ "projectId": desktop.project_id().await, "sourceTaskId": null });
        desktop.send::<workflows::Create>(asked).await.unwrap();
    };
    desktop.heard(plans, is_changed).await;
    desktop
        .send::<monitor::Unsubscribe>(json!({}))
        .await
        .unwrap();
    desktop.desk.finish().await;
}

#[tokio::test]
async fn the_details_of_a_task_come_with_what_its_project_says() {
    let desktop = start();
    let task = desktop.create("look at me", "To Do").await;
    let project = desktop
        .send::<project_messages::GetCurrent>(json!({}))
        .await
        .unwrap()
        .unwrap();
    desktop.team_file().await;
    let branch = json!({ "branch": "develop" });
    desktop
        .send::<board_config::SetDefaultBaseBranch>(branch)
        .await
        .unwrap();
    let shortcuts = json!({ "actions": [{ "id": "s", "label": "Open", "command": "code ." }], "target": "local" });
    desktop
        .send::<board_config::SetShortcuts>(shortcuts)
        .await
        .unwrap();

    // Somebody took a line out of the second one by hand.
    let local = Path::new(&project.path).join("kangentic.local.json");
    let mut file: Value = serde_json::from_str(&std::fs::read_to_string(&local).unwrap()).unwrap();
    let broken = json!({ "id": "b", "command": "run" });
    file["shortcuts"].as_array_mut().unwrap().push(broken);
    std::fs::write(&local, file.to_string()).unwrap();

    let asked = json!({ "projectId": project.id, "taskId": task.id });
    // A service may have read the file before that change. The core then hears of it from its watcher.
    let changed = async {
        loop {
            let asking = desktop.send::<monitor::GetTaskDetail>(asked.clone());
            let detail = asking.await.unwrap().unwrap();
            if detail.shortcuts.len() > 1 {
                return detail;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    let changed = tokio::time::timeout(Duration::from_secs(30), changed).await;
    let detail = changed.expect("the core never heard of the change");
    assert_eq!(detail.task, task);
    assert_eq!(
        (&detail.project_id, &detail.project_name),
        (&project.id, &project.name)
    );
    assert_eq!(detail.project_path, project.path);
    assert_eq!(detail.swimlanes, desktop.columns().await);
    assert_eq!(detail.config.default_base_branch, "develop");
    let expected = json!([
        { "id": "s", "label": "Open", "command": "code .", "source": "local" },
        { "id": "b", "label": "", "command": "run", "source": "local" },
    ]);
    assert_eq!(json!(detail.shortcuts), expected);

    for (project_id, task_id) in [
        (project.id.as_str(), "nobody"),
        ("nothing", task.id.as_str()),
    ] {
        let asked = json!({ "projectId": project_id, "taskId": task_id });
        assert!(
            desktop
                .send::<monitor::GetTaskDetail>(asked)
                .await
                .unwrap()
                .is_none()
        );
    }

    // The main window opens the task as if its notice was clicked.
    let reveal = async { desktop.send::<monitor::RevealTask>(asked).await.unwrap() };
    let is_clicked = |push: &SentPush| push.read::<notifications::OnClicked>().is_some();
    let heard = desktop.heard(reveal, is_clicked).await;
    let clicked: notifications::OnClicked = heard.last().unwrap().read().unwrap();
    assert_eq!((clicked.project_id, clicked.task_id), (project.id, task.id));
    desktop.desk.finish().await;
}

#[tokio::test]
async fn a_process_no_report_named_counts_as_ended() {
    let desktop = start();
    let stopped = desktop
        .send::<leftover_processes::Stop>(json!({ "processId": "p" }))
        .await;
    assert_eq!(stopped.unwrap(), LeftoverStopOutcome::Ended);
    let ended = desktop
        .send::<leftover_processes::Check>(json!({ "processIds": ["p", "q"] }))
        .await;
    assert!(ended.unwrap().is_empty());
    desktop.desk.finish().await;
}

#[tokio::test]
async fn the_details_of_a_task_open_where_they_are_asked_for_and_once() {
    let desktop = start();
    let asked = json!({ "projectId": "p", "taskId": "t", "host": "board" });
    let open = async {
        let destination = desktop
            .send::<task_detail_ownership::RequestOpen>(asked.clone())
            .await
            .unwrap();
        assert!(matches!(
            destination,
            TaskDetailDestination::OpenHere {
                closed_elsewhere: None,
                ..
            }
        ));
    };
    let is_told = |push: &SentPush| push.read::<task_detail_ownership::OnOpenHere>().is_some();
    let heard = desktop.heard(open, is_told).await;
    let told: task_detail_ownership::OnOpenHere = heard.last().unwrap().read().unwrap();
    assert_eq!(
        (told.task_id.as_str(), told.host),
        ("t", TaskDetailHost::Board)
    );
    assert_eq!(
        heard.last().unwrap().to,
        Some(1),
        "only the page that asked"
    );

    // The page says that it shows them now, so the next one who asks is sent there.
    let shown = json!({ "host": "board", "entries": [{ "projectId": "p", "taskId": "t" }] });
    desktop
        .send::<task_detail_ownership::SyncOwned>(shown)
        .await
        .unwrap();
    let again = desktop
        .send::<task_detail_ownership::RequestOpen>(asked)
        .await
        .unwrap();
    assert!(
        matches!(again, TaskDetailDestination::FocusedExisting { .. }),
        "{again:?}"
    );

    // The monitor in a window of its own takes them. The page that shows them is told to close them, and no other is.
    let taken = async {
        let monitor = SenderPage {
            id: 2,
            is_destroyed: false,
        };
        let asked = json!({ "projectId": "p", "taskId": "t", "host": "monitor" });
        let asked: task_detail_ownership::RequestOpen = message(asked);
        desktop.desk.answer(monitor, asked).await.unwrap();
    };
    let heard = desktop.heard(taken, is_told).await;
    let [close, open] = heard.as_slice() else {
        panic!("{heard:?}");
    };
    assert!(close.read::<task_detail_ownership::OnCloseHere>().is_some());
    assert_eq!((close.to, open.to), (Some(1), Some(2)));
    desktop.desk.finish().await;
}

#[tokio::test]
async fn a_window_that_is_gone_shows_no_task_any_more() {
    let desktop = start();
    let shows = json!({ "host": "monitor", "entries": [{ "projectId": "p", "taskId": "t" }] });
    let elsewhere = async || {
        let asked = json!({ "projectId": "p", "taskId": "t", "host": "board" });
        let opened = desktop
            .send::<task_detail_ownership::RequestOpen>(asked)
            .await;
        match opened.unwrap() {
            TaskDetailDestination::OpenHere {
                closed_elsewhere, ..
            } => closed_elsewhere.is_some(),
            focused @ TaskDetailDestination::FocusedExisting { .. } => panic!("{focused:?}"),
        }
    };
    let works = async |window: Window| {
        let shows: task_detail_ownership::SyncOwned = message(shows);
        window.request(&shows).await.unwrap();
        assert!(elsewhere().await, "the window has it");
        drop(window);
        while elsewhere().await {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    desktop.with_window(works).await;
}

/// The page gets its answers, and there is no id by which anybody could tell this install.
#[tokio::test]
async fn what_a_page_counts_is_taken_and_nobody_has_an_id() {
    let desktop = start();
    let failed = json!({ "message": "it broke", "context": null });
    desktop
        .send::<analytics::TrackRendererError>(failed)
        .await
        .unwrap();
    let used = json!({ "feature": "browser_pane" });
    desktop
        .send::<analytics::TrackFeatureUsed>(used)
        .await
        .unwrap();
    let id = desktop.send::<analytics::GetClientId>(json!({})).await;
    assert_eq!(id.unwrap(), None);
    desktop.desk.finish().await;
}
