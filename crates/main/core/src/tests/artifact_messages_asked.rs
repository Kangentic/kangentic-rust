//! The messages about a task's artifacts, asked of the running core. The folder, the database and the server are read
//! back. What is expected is what the handlers of `local-artifacts.ts` do for a task whose agent does not run.

use std::time::Duration;

use kangentic_artifact_viewer::bridge::messages::local_artifacts as asked;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use super::board_messages::cell;
use super::*;

/// A task, the id of its project and the folder its artifacts are kept in.
async fn task_with_folder(desktop: &Desktop) -> (Task, String, std::path::PathBuf) {
    let project = desktop
        .send::<project_messages::GetCurrent>(json!({}))
        .await
        .unwrap()
        .unwrap();
    let task = desktop.create("drawn", "To Do").await;
    let folder = Path::new(&project.path)
        .join(".kangentic")
        .join("artifacts")
        .join(&task.id);
    (task, project.id, folder)
}

/// What the core's own server says to a plain request, head and body.
async fn fetched(url: &str) -> String {
    let rest = url.strip_prefix("http://").unwrap();
    let (host, path) = rest.split_once('/').unwrap();
    assert!(host.starts_with("127.0.0.1:"), "{url}");
    let mut stream = TcpStream::connect(host).await.unwrap();
    let request = format!("GET /{path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).await.unwrap();
    String::from_utf8_lossy(&answer).into_owned()
}

// runs-here: the server listens on 127.0.0.1
#[tokio::test]
async fn a_task_that_is_done_loses_its_artifacts_only_when_the_setting_says_so() {
    let desktop = start();
    for (on_done, is_kept) in [("keep", true), ("delete", false)] {
        let settings = json!({ "config": { "artifacts": { "onDone": on_done } } });
        desktop.send::<config::Set>(settings).await.unwrap();
        let (task, project, folder) = task_with_folder(&desktop).await;
        let of_task = json!({ "taskId": task.id, "projectId": project });
        let canvas = desktop
            .send::<asked::NewCanvas>(of_task.clone())
            .await
            .unwrap();
        desktop.move_to(&task, "Done", None).await;
        // They go after the answer to the move.
        let gone = async {
            loop {
                match desktop.send::<asked::List>(of_task.clone()).await {
                    Ok(listed) if listed.is_empty() && !folder.join(&canvas.id).exists() => break,
                    // Windows refuses a look at a file that is just being deleted.
                    Err(error) if is_kept => panic!("{error:?}"),
                    _ => {}
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        };
        let limit = Duration::from_secs(if is_kept { 1 } else { 30 });
        let is_gone = tokio::time::timeout(limit, gone).await.is_ok();
        assert_eq!(is_gone, !is_kept, "{on_done}");
    }
}

// runs-here: the server listens on 127.0.0.1
#[tokio::test]
async fn a_canvas_is_kept_in_the_projects_folder_shown_and_deleted() {
    let desktop = start();
    let (task, project, folder) = task_with_folder(&desktop).await;
    let of_task = json!({ "taskId": task.id, "projectId": project });
    assert_eq!(
        desktop.send::<asked::List>(of_task.clone()).await.unwrap(),
        []
    );

    let canvas = desktop
        .send::<asked::NewCanvas>(of_task.clone())
        .await
        .unwrap();
    assert_eq!(canvas.versions.len(), 1);
    let kept = folder.join(&canvas.id);
    assert!(kept.join("artifact.json").is_file());
    assert!(kept.join("v1").is_dir());
    let index = cell(&desktop, "SELECT local_artifacts FROM tasks")
        .await
        .unwrap();
    assert!(index.contains(&canvas.id), "{index}");
    assert_eq!(
        desktop.send::<asked::List>(of_task).await.unwrap(),
        std::slice::from_ref(&canvas)
    );

    let one = json!({ "taskId": task.id, "artifactId": canvas.id, "projectId": project });
    let shown = desktop.send::<asked::Urls>(one.clone()).await.unwrap();
    let answer = fetched(&shown.viewer_url).await;
    assert!(answer.starts_with("HTTP/1.1 "), "{answer}");

    // No page can be drawn, and that is an answer and no crash.
    let mut still = one.clone();
    still["version"] = json!(1);
    assert!(desktop.send::<asked::Still>(still).await.is_err());

    desktop.send::<asked::Delete>(one).await.unwrap();
    assert!(!kept.exists());
    let index = cell(&desktop, "SELECT local_artifacts FROM tasks").await;
    assert!(index.is_none_or(|index| !index.contains(&canvas.id)));
}

#[tokio::test]
async fn a_file_that_is_dropped_becomes_an_original() {
    let desktop = start();
    let (task, project, folder) = task_with_folder(&desktop).await;
    let import = |input: Value| json!({ "taskId": task.id, "input": input, "projectId": project });
    let dropped = import(json!({ "fileName": "page.html", "dataBase64": "PHA+aGk8L3A+" }));
    let saved = desktop.send::<asked::ImportFile>(dropped).await.unwrap();
    assert_eq!(saved.name, "page");
    let original = folder.join(&saved.id).join("original");
    let files = std::fs::read_dir(&original).unwrap();
    let texts: Vec<String> = files
        .map(|file| std::fs::read_to_string(file.unwrap().path()).unwrap())
        .collect();
    assert!(
        texts.iter().any(|text| text.contains("<p>hi</p>")),
        "{texts:?}"
    );

    // The original takes any file of the computer. This one takes those of the test projects.
    let outside = desktop
        .guard
        .data_dir()
        .join("index.db")
        .display()
        .to_string();
    let refused = desktop
        .send::<asked::ImportFile>(import(
            json!({ "fileName": "index.db", "sourcePath": outside }),
        ))
        .await;
    assert!(refused.is_err());
    let inside = Path::new(&desktop.project_path().await).join("notes.html");
    std::fs::write(&inside, "<p>notes</p>").unwrap();
    let inside = json!({ "fileName": "notes.html", "sourcePath": inside.display().to_string() });
    assert_eq!(
        desktop
            .send::<asked::ImportFile>(import(inside))
            .await
            .unwrap()
            .name,
        "notes"
    );
}

#[tokio::test]
async fn notes_on_a_canvas_wait_for_the_next_agent_of_the_task() {
    let desktop = start();
    let (task, project, _) = task_with_folder(&desktop).await;
    let of_task = json!({ "taskId": task.id, "projectId": project });
    let canvas = desktop.send::<asked::NewCanvas>(of_task).await.unwrap();
    let input = json!({ "kind": "notes", "artifactId": canvas.id, "version": 1,
        "notes": [{ "number": 1, "text": "Make it blue", "board": null }] });
    let send = json!({ "taskId": task.id, "input": input, "projectId": project });
    let sent = desktop.send::<asked::Send>(send).await.unwrap();
    assert_eq!(json!(sent.outcome), "held");
    assert_eq!(sent.session_id, None);
    let held = cell(&desktop, "SELECT message FROM session_messages_sent")
        .await
        .unwrap();
    assert!(held.contains("Make it blue"), "{held}");

    let publish =
        json!({ "taskId": task.id, "artifactId": canvas.id, "version": 1, "projectId": project });
    assert!(
        desktop.send::<asked::Publish>(publish).await.is_err(),
        "nobody can publish"
    );
}

// runs-here: it listens on 127.0.0.1 alone, and starts no process
#[tokio::test]
async fn a_rule_of_the_design_guide_is_saved_and_read_by_an_agent() {
    let desktop = start();
    let rule = json!({ "id": "mine-1", "at": "2026-01-01T00:00:00.000Z", "text": "Use one accent color", "after": null });
    let edit = json!({ "edit": { "opened": [], "changes": [rule] } });
    let saved = desktop.send::<asked::SaveDesignGuide>(edit).await;
    let saved = saved.unwrap();
    assert!(saved.persisted);
    let config = std::fs::read_to_string(desktop.guard.data_dir().join("config.json")).unwrap();
    assert!(config.contains("Use one accent color"), "{config}");
    let agent = super::tool_server_asked::Agent::of(&desktop).await;
    let read = json!({ "action": "read" });
    let guide = agent.does("kangentic_design_guide", read).await;
    assert!(guide.contains("Use one accent color"), "{guide}");
}
