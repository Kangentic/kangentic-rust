//! What the parts of the core share: the main window's page and what it is told, and the projects. The values of a push
//! are those that the original sends on its channel, in its order.

use std::sync::Arc;

use kangentic_automations::FailureWindow as _;
use kangentic_ipc_session_handlers::transcription::DictationText;
use kangentic_ipc_task_handlers::monitor::MonitorPushes as _;
use kangentic_ipc_task_handlers::projects::ProjectWindow as _;
use kangentic_ipc_task_lifecycle::app::MainWindow as _;
use kangentic_monitor::MonitorProjects;
use kangentic_pr::linking::ProjectContext;
use kangentic_retrieval_index::app::KnownProjects;
use kangentic_shared_types::{SpawnWarningKind, ipc};
use kangentic_transcription::owners::DictationWindow as _;
use kangentic_workflows::app::{Databases as _, Projects as _};

use super::window_asked::desktop_of;
use super::*;
use crate::dictation::PagesOfDictation;
use crate::messages::MAIN_PAGE;
use crate::shared::{AppProjects, MainPage};

/// The main window's page, as the parts of the core have it.
pub fn page_of(desk: &Desk) -> MainPage {
    MainPage {
        pushes: desk.pushes.clone(),
        page: Arc::default(),
        link: desk.window.clone(),
    }
}

// runs-here: the core is a task of this test, and the only process is git, in a temp folder
#[tokio::test]
async fn the_main_window_hears_what_went_wrong_with_every_value_at_its_place() {
    let desktop = start();
    let stopped = json!({ "projectId": "p", "taskId": "t", "taskTitle": "Fix it",
        "failure": { "kind": "exit-code", "exitCode": 3, "detail": "no such file" } });
    let command = json!({ "taskId": "t", "taskTitle": "Fix it", "projectId": "p", "state": "failed",
        "command": "/test", "reason": "It ended", "interruptedTurn": true, "escalated": false });
    let expired = json!({ "projectId": "p", "taskId": "t", "taskTitle": "Fix it",
        "lastActiveAt": "2026-01-02T03:04:05.000Z" });
    let expected = [
        (ipc::STOP_SCRIPT_FAILED, json!({ "event": stopped })),
        (
            ipc::AUTOMATION_RUNS_INTERRUPTED,
            json!({ "summary": { "projectId": "p", "count": 2 } }),
        ),
        (ipc::TASK_PR_LINK_CHANGED, json!({ "projectId": "p" })),
        (ipc::PROJECT_LIST_CHANGED, json!({})),
        (ipc::TASK_AUTO_COMMAND_RESULT, json!({ "result": command })),
        (
            ipc::TASK_SPAWN_WARNING,
            json!({ "taskId": "t", "message": "It is old", "projectId": "p", "kind": "base-not-refreshed" }),
        ),
        (
            ipc::MONITOR_PEEK,
            json!({ "peeks": { "s": ["one", "two"] } }),
        ),
        (
            ipc::TRANSCRIBE_PARTIAL,
            json!({ "dictationSessionId": "d", "text": "hello" }),
        ),
        (
            ipc::TRANSCRIBE_FINAL,
            json!({ "dictationSessionId": "d", "text": "hello there" }),
        ),
        (ipc::TASK_CONVERSATION_EXPIRED, json!({ "notice": expired })),
    ];

    let tells = move |desk: &Desk| {
        let page = page_of(desk);
        page.stop_script_failed(&serde_json::from_value(stopped).unwrap());
        page.runs_interrupted("p", 2);
        page.links_changed("p").unwrap();
        page.project_list_changed();
        page.auto_command_result(&serde_json::from_value(command).unwrap())
            .unwrap();
        let kind = SpawnWarningKind::BaseNotRefreshed;
        page.spawn_warning("t", "It is old", Some("p"), kind);
        page.peeks(&serde_json::from_value(json!({ "s": ["one", "two"] })).unwrap());
        let pages = PagesOfDictation::new(&desktop_of(desk));
        let dictation_session_id = "d".to_owned();
        pages.of(None).send(DictationText::Partial {
            dictation_session_id: dictation_session_id.clone(),
            text: "hello".to_owned(),
        });
        pages.of(Some(5)).send(DictationText::Final {
            dictation_session_id,
            text: "hello there".to_owned(),
        });
        page.conversation_expired(&serde_json::from_value(expired).unwrap());
        Ok(())
    };
    let work = async { desktop.desk.ask(tells).await.unwrap() };
    let is_last = |push: &SentPush| push.channel == ipc::TASK_CONVERSATION_EXPIRED;
    let heard = desktop.heard(work, is_last).await;
    // Another part may say something of its own meanwhile.
    let of_test = |push: &SentPush| expected.iter().any(|(channel, _)| push.channel == *channel);
    // What was said goes to the window that pressed, and would be typed in any other.
    let said = heard
        .iter()
        .filter(|push| push.channel.starts_with("transcribe:"));
    let said_to: Vec<_> = said.map(|push| push.to).collect();
    assert_eq!(said_to, [Some(MAIN_PAGE), Some(5)]);
    let heard: Vec<(&str, Value)> = heard
        .iter()
        .filter(|push| of_test(push))
        .map(|push| (push.channel.as_str(), push.params.clone()))
        .collect();
    assert_eq!(heard, expected);
}

// runs-here: the only process is git, in a temp folder
#[tokio::test]
async fn a_part_gets_the_open_project_and_none_that_is_hidden_or_outside() {
    let desktop = start();
    desktop.create("Water the plants", "To Do").await;
    let (own, own_path) = (desktop.project_id().await, desktop.project_path().await);
    let asked = json!({ "projectId": own, "sourceTaskId": null });
    let planned = desktop.send::<messages::workflows::Create>(asked);
    let planned = planned.await.unwrap().id;
    let other = desktop.made("Orchard").await;
    let elsewhere = tempfile::tempdir().unwrap();
    let outside = elsewhere.path().display().to_string();

    let looks = move |desk: &Desk| {
        let projects = AppProjects::new(desk);
        let about = |id: &str, path: Option<&str>| ProjectContext {
            project_id: Some(id.to_owned()),
            project_path: path.map(str::to_owned),
        };
        let context = |id: Option<&str>| projects.context(id).map_err(|error| error.to_string());
        let of_own = about(&own, Some(&own_path));
        assert_eq!(context(None), Ok(of_own.clone()));
        let of_other = about(&other.id, Some(&other.path));
        assert_eq!(context(Some(&other.id)), Ok(of_other));
        assert_eq!(context(Some("nobody")), Ok(about("nobody", None)));

        let mut titles = Vec::new();
        let read = projects.peek(&own, &mut |connection| {
            let sql = "SELECT title FROM tasks";
            titles.push(connection.query_row(sql, [], |row| row.get::<_, String>(0)));
            Ok(())
        });
        read.unwrap();
        assert_eq!(titles, [Ok("Water the plants".to_owned())]);
        // The monitor names the workflow of a row.
        let workflow = |project: &str| {
            let found = MonitorProjects::workflow(&projects, project, &planned).unwrap();
            found.map(|workflow| workflow.id)
        };
        assert_eq!(workflow(&own).as_ref(), Some(&planned));
        assert_eq!([workflow(&other.id), workflow("nobody")], [None, None]);

        // The table names another folder now. The open project stays where it was opened.
        for id in [&own, &other.id] {
            desk.projects(|projects| projects.update_path(id, &outside))?;
        }
        assert_eq!(context(None), Ok(of_own));
        let refused = context(Some(&other.id)).unwrap_err();
        assert!(refused.contains("is not a project inside"), "{refused}");
        let refused = KnownProjects::get(&projects, &other.id).unwrap_err();
        assert!(
            refused.message.contains("is not a project inside"),
            "{}",
            refused.message
        );

        let hidden = || {
            let ids = [own.as_str(), other.id.as_str(), "nobody"];
            ids.map(|id| projects.is_hidden(id).unwrap())
        };
        assert_eq!(hidden(), [false; 3]);
        let remove_its_host =
            "INSERT INTO ssh_hosts (id, name, destination, created_at, removed_at)
                               VALUES ('h', 'Box', 'dev@box', 't', 't');
                               UPDATE projects SET remote_host_id = 'h', remote_path = '/srv/work'
                               WHERE name = 'Orchard';";
        desk.databases
            .global()?
            .execute_batch(remove_its_host)
            .unwrap();
        assert_eq!(hidden(), [false, true, false]);
        assert_eq!(context(Some(&other.id)), Ok(about(&other.id, None)));

        projects.open.close();
        assert_eq!(context(None), Ok(ProjectContext::default()));
        Ok(())
    };
    desktop.desk.ask(looks).await.unwrap();
}
