//! The cases of `tests/unit/artifact-picture-route.test.ts`, over real databases in a folder of the test.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use kangentic_db_repositories::{SwimlaneRepository, TaskRepository};
use kangentic_devtools::artifact_picture::{
    ArtifactBoards, ArtifactTask, BoardPng, respond_artifact_picture,
};
use kangentic_devtools::reply::{Reply, Unexpected};
use kangentic_shared_types::{LocalArtifact, Number, Project, Task, TaskCreateInput};
use serde_json::{Value, json};

use crate::fakes::TestData;

const ARTIFACT: &str = "abcdefghijkl";

#[derive(Default)]
pub struct Boards {
    holds_nothing: bool,
    draws_nothing: bool,
    /// The project, task and artifact each look was for.
    looks: Mutex<Vec<[String; 3]>>,
    drawn: Mutex<Vec<(Number, Number)>>,
}

#[async_trait]
impl ArtifactBoards for Boards {
    async fn artifact(
        &self,
        task: &ArtifactTask,
        artifact_id: &str,
    ) -> Result<Option<LocalArtifact>, Unexpected> {
        let look = [&task.project.path, &task.task_id, artifact_id].map(str::to_owned);
        self.looks.lock().unwrap().push(look);
        let artifact = json!({
            "id": artifact_id, "taskId": task.task_id, "name": "Pricing page", "kind": "page",
            "original": null, "nextVersion": 2, "createdAt": "", "updatedAt": "",
            "versions": [{ "number": 1, "savedAt": "", "bytes": 1, "files": 1 }],
        });
        Ok((!self.holds_nothing).then(|| serde_json::from_value(artifact).unwrap()))
    }

    async fn board(
        &self,
        _: &ArtifactTask,
        _: &LocalArtifact,
        version: Number,
        board: Number,
    ) -> Result<Option<BoardPng>, Unexpected> {
        self.drawn.lock().unwrap().push((version, board));
        Ok((!self.draws_nothing).then(|| BoardPng {
            png: b"png-bytes".to_vec(),
            width: 640,
            height: 480,
        }))
    }
}

/// A project with one task.
pub struct Board {
    pub test: TestData,
    project_id: String,
    project_path: String,
    pub task_id: String,
}

impl Board {
    pub fn new() -> Self {
        let test = TestData::new();
        let project = test.add_project("contoso-web");
        let task_id = {
            let database = test.data.databases.project(&project.id).unwrap();
            let lanes = SwimlaneRepository::new(&database, &*test.data.stamps);
            let input = json!({
                "title": "Pricing", "description": "", "swimlane_id": lanes.list_home().unwrap()[0].id,
            });
            let input: TaskCreateInput = serde_json::from_value(input).unwrap();
            let tasks = TaskRepository::new(&database, &*test.data.stamps);
            tasks.create(input).unwrap().id
        };
        Self {
            test,
            project_id: project.id,
            project_path: project.path,
            task_id,
        }
    }

    pub fn project(&self) -> Project {
        let project = self
            .test
            .data
            .with_projects(|projects| projects.get_by_id(&self.project_id));
        project.unwrap().unwrap()
    }

    pub fn task(&self) -> Task {
        let database = self.test.data.databases.project(&self.project_id).unwrap();
        let tasks = TaskRepository::new(&database, &*self.test.data.stamps);
        tasks.get_by_id(&self.task_id).unwrap().unwrap()
    }

    pub fn body(&self) -> Value {
        json!({
            "projectId": self.project_id, "taskId": self.task_id, "artifactId": ARTIFACT,
            "version": 1, "board": 0,
        })
    }

    fn body_with(&self, key: &str, value: Value) -> Value {
        let mut body = self.body();
        body[key] = value;
        body
    }

    async fn ask(&self, body: &Value, boards: &Arc<Boards>) -> Reply {
        let app = (
            self.test.data.clone(),
            Arc::clone(boards) as Arc<dyn ArtifactBoards>,
        );
        respond_artifact_picture(body, Some(app))
            .await
            .unwrap_or_else(|refusal| refusal)
    }
}

fn refusal(reply: &Reply) -> (u16, &str, &str) {
    let error = &reply.body.as_ref().unwrap()["error"];
    let text = |key: &str| error[key].as_str().unwrap();
    (reply.status, text("kind"), text("detail"))
}

#[tokio::test]
async fn answers_the_picture_of_a_board() {
    let board = Board::new();
    let boards = Arc::new(Boards::default());
    let reply = board.ask(&board.body(), &boards).await;
    assert_eq!(
        reply,
        Reply::ok(&json!({ "png": "cG5nLWJ5dGVz", "width": 640, "height": 480 }))
    );
    assert_eq!(
        *boards.looks.lock().unwrap(),
        [[
            board.project_path.clone(),
            board.task_id.clone(),
            ARTIFACT.to_owned()
        ]]
    );
    assert_eq!(
        *boards.drawn.lock().unwrap(),
        [(Number::new(1.0), Number::ZERO)]
    );

    let refused = respond_artifact_picture(&board.body(), None)
        .await
        .unwrap_err();
    let detail = "The app has not finished starting.";
    assert_eq!(refusal(&refused), (503, "no-ipc-context", detail));
}

/// An id that is malformed must reach neither a database nor the folder of the artifacts.
#[tokio::test]
async fn refuses_a_malformed_request_before_it_looks() {
    let board = Board::new();
    let boards = Arc::new(Boards::default());
    let ids = "Provide \"projectId\", \"taskId\" and \"artifactId\".";
    for body in [
        Value::Null,
        board.body_with("projectId", Value::Null),
        board.body_with("projectId", json!(7)),
        board.body_with("taskId", Value::Null),
        board.body_with("taskId", json!("../task")),
        board.body_with("taskId", json!("..")),
        board.body_with("artifactId", Value::Null),
        board.body_with("artifactId", json!("short")),
        board.body_with("artifactId", json!("ABCDEFGHIJKL")),
    ] {
        let reply = board.ask(&body, &boards).await;
        assert_eq!(refusal(&reply), (400, "missing-field", ids), "{body}");
    }
    let version = "Provide \"version\" as a whole number from 1.";
    let place = "Provide \"board\" as a whole number from 0.";
    for (key, value, detail) in [
        ("version", json!(1.5), version),
        ("version", json!(0), version),
        ("version", json!("1"), version),
        ("version", Value::Null, version),
        ("board", json!(-1), place),
        ("board", json!(0.5), place),
        ("board", Value::Null, place),
    ] {
        let body = board.body_with(key, value);
        let reply = board.ask(&body, &boards).await;
        assert_eq!(refusal(&reply), (400, "missing-field", detail), "{body}");
    }
    assert!(boards.looks.lock().unwrap().is_empty());
}

#[tokio::test]
async fn names_what_there_is_none_of() {
    let board = Board::new();
    let no_database = board.test.add_project("spring-petclinic").id;
    let boards = Arc::new(Boards::default());
    for project_id in ["gone", "../outside", &no_database] {
        let reply = board
            .ask(&board.body_with("projectId", json!(project_id)), &boards)
            .await;
        let detail = format!("No project {project_id}.");
        assert_eq!(refusal(&reply), (404, "unknown-project", detail.as_str()));
    }
    let reply = board
        .ask(&board.body_with("taskId", json!("task-gone")), &boards)
        .await;
    let detail = format!("Project {} has no task task-gone.", board.project_id);
    assert_eq!(refusal(&reply), (404, "unknown-task", detail.as_str()));
    assert!(boards.looks.lock().unwrap().is_empty());

    let reply = board
        .ask(&board.body_with("version", json!(2)), &boards)
        .await;
    let detail = format!("Task {} has no v2 of artifact {ARTIFACT}.", board.task_id);
    assert_eq!(refusal(&reply), (404, "unknown-artifact", detail.as_str()));
    let empty = Arc::new(Boards {
        holds_nothing: true,
        ..Boards::default()
    });
    let reply = board.ask(&board.body(), &empty).await;
    let detail = format!("Task {} has no v1 of artifact {ARTIFACT}.", board.task_id);
    assert_eq!(refusal(&reply), (404, "unknown-artifact", detail.as_str()));
    assert!(boards.drawn.lock().unwrap().is_empty() && empty.drawn.lock().unwrap().is_empty());

    let blank = Arc::new(Boards {
        draws_nothing: true,
        ..Boards::default()
    });
    let reply = board.ask(&board.body(), &blank).await;
    let detail = "Board 0 of v1 drew no picture.";
    assert_eq!(refusal(&reply), (422, "not-drawn", detail));
}
