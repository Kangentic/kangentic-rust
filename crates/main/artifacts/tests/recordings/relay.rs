//! The owner's words as a task's own agent hands them on, with the cases of `artifact-notes-relay.test.ts`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use futures_util::FutureExt;
use futures_util::future::{BoxFuture, ready};
use kangentic_agent_common::Platform;
use kangentic_artifacts::artifacts::ArtifactError as DesignError;
use kangentic_artifacts::artifacts::drawing_folder::drawing_folder_for;
use kangentic_artifacts::artifacts::outside::Projects;
use kangentic_artifacts::error::Result;
use kangentic_artifacts::notes_relay::{
    NotesRelay, RelayDesigner, RelayOutcome, RelayedNotes, relay_reporter,
};
use kangentic_artifacts::store::{ArtifactFileInput, SaveVersionInput};
use kangentic_database::SystemStamps;
use kangentic_db_repositories::TaskRepository;
use kangentic_shared_types::{Number, Project, Task};
use serde_json::json;
use tokio::task::yield_now;

use super::delivery::{Rig, project, until};

struct Designer {
    refusal: Mutex<Option<&'static str>>,
    is_up: AtomicBool,
    session: Mutex<Option<&'static str>>,
    asked: Mutex<Vec<(String, String)>>,
}

impl RelayDesigner for Designer {
    fn refusal(&self, _project_id: &str, _task_id: &str) -> Result<Option<String>> {
        Ok(self.refusal.lock().unwrap().map(str::to_owned))
    }

    fn is_up(&self, _task_id: &str) -> bool {
        self.is_up.load(Ordering::SeqCst)
    }

    fn session(
        &self,
        project_id: &str,
        task_id: &str,
    ) -> BoxFuture<'static, Result<Option<String>>> {
        let asked = (project_id.to_owned(), task_id.to_owned());
        self.asked.lock().unwrap().push(asked);
        let session = self.session.lock().unwrap().map(str::to_owned);
        ready(
            session
                .map(Some)
                .ok_or_else(|| super::support::plain_error("start failed")),
        )
        .boxed()
    }
}

struct OneProject(Mutex<Option<Project>>);

impl Projects for OneProject {
    fn get(&self, _project_id: &str) -> Result<Option<Project>, DesignError> {
        Ok(self.0.lock().unwrap().clone())
    }

    fn has_any(&self) -> Result<bool, DesignError> {
        Ok(true)
    }

    fn current(&self) -> Option<String> {
        None
    }
}

struct Setup {
    rig: Rig,
    designer: Arc<Designer>,
    projects: Arc<OneProject>,
    relay: NotesRelay,
    task: Task,
    artifact_id: String,
}

impl Setup {
    async fn new() -> Self {
        let rig = Rig::new();
        let project = project(&rig.folder.path().to_string_lossy());
        let task_id = rig.databases.add_task("Pricing");
        let task = rig.databases.connection(|connection| {
            let tasks = TaskRepository::new(connection, &SystemStamps);
            tasks.get_by_id(&task_id).unwrap().unwrap()
        });
        let store = rig
            .artifacts
            .store(&rig.artifacts.place_of(&project))
            .unwrap();
        let input = SaveVersionInput {
            task_id,
            name: Some("Pricing page".to_owned()),
            files: vec![ArtifactFileInput::bytes("index.html", "<p>one</p>")],
            ..SaveVersionInput::default()
        };
        let artifact_id = store.save_version(&input).await.unwrap().artifact.id;
        let designer = Arc::new(Designer {
            refusal: Mutex::default(),
            is_up: AtomicBool::new(true),
            session: Mutex::new(Some("design-session")),
            asked: Mutex::default(),
        });
        let projects = Arc::new(OneProject(Mutex::new(Some(project))));
        let relay = NotesRelay {
            designer: designer.clone(),
            projects: projects.clone(),
            databases: rig.databases.clone(),
            artifacts: rig.artifacts.clone(),
            deliveries: rig.deliveries.clone(),
            reporter: relay_reporter(rig.reports.clone()),
        };
        Self {
            rig,
            designer,
            projects,
            relay,
            task,
            artifact_id,
        }
    }

    async fn relay(&self) -> Result<RelayOutcome, String> {
        let notes = RelayedNotes {
            artifact_id: self.artifact_id.clone(),
            version: Number::from(1),
            notes: "Option 2, badge in green".to_owned(),
        };
        let relayed = self.relay.relay("project-1", &self.task, notes).await;
        relayed.map_err(|error| error.to_string())
    }

    /// The notes kept for the next version, and who sent each.
    async fn kept(&self) -> serde_json::Value {
        let place = self
            .rig
            .artifacts
            .place(&self.rig.folder.path().to_string_lossy())
            .unwrap();
        let store = self.rig.artifacts.store(&place).unwrap();
        let artifact = store
            .get(&self.task.id, &self.artifact_id)
            .await
            .unwrap()
            .unwrap();
        json!([artifact.pending_prompt, artifact.pending_prompt_from])
    }
}

#[tokio::test]
async fn sends_the_words_as_a_note_of_the_task_agent() {
    let setup = Setup::new().await;
    assert_eq!(setup.relay().await, Ok(RelayOutcome::Sent));
    let pastes = setup.rig.terminals.pastes.lock().unwrap().clone();
    assert_eq!(pastes.len(), 1);
    assert_eq!(pastes[0].session_id, "design-session");
    assert!(!pastes[0].is_from_person);
    let message = &pastes[0].text;
    assert!(message.contains("Option 2, badge in green"));
    assert!(message.contains("version=\"1\""));
    let asked = [("project-1".to_owned(), setup.task.id.clone())];
    assert_eq!(*setup.designer.asked.lock().unwrap(), asked);
    assert_eq!(
        setup.kept().await,
        json!([["Option 2, badge in green"], ["task_agent"]])
    );
    // The folder of the task as it is then.
    let folder = drawing_folder_for(
        Platform::current(),
        &setup.task.id,
        None,
        &setup.rig.folder.path().to_string_lossy(),
    );
    assert!(message.contains(&folder), "{message}");

    setup.rig.databases.connection(|connection| {
        connection
            .execute("DELETE FROM tasks WHERE id = ?", [&setup.task.id])
            .unwrap();
    });
    setup.relay().await.unwrap();
    assert!(!setup.rig.pasted()[1].contains(&folder));
}

#[tokio::test]
async fn says_why_the_words_cannot_go() {
    let setup = Setup::new().await;
    let refusal = "The Design agent cannot take this now.";
    *setup.designer.refusal.lock().unwrap() = Some(refusal);
    assert_eq!(setup.relay().await, Err(refusal.to_owned()));

    *setup.designer.refusal.lock().unwrap() = None;
    setup.rig.next_paste_fails();
    assert_eq!(setup.relay().await, Err("the terminal closed".to_owned()));
    assert_eq!(setup.rig.reports.errors.lock().unwrap().len(), 0);

    *setup.projects.0.lock().unwrap() = None;
    assert_eq!(
        setup.relay().await,
        Err("That project is no longer open.".to_owned())
    );
    assert_eq!(setup.rig.pasted().len(), 1);
}

#[tokio::test]
async fn answers_at_once_while_the_design_agent_starts() {
    let setup = Setup::new().await;
    setup.designer.is_up.store(false, Ordering::SeqCst);
    let go_on = setup.rig.hold_next_paste();
    assert_eq!(setup.relay().await, Ok(RelayOutcome::Starting));
    until(|| !setup.rig.pasted().is_empty()).await;
    go_on.send(()).unwrap();

    // A start that fails is reported, for the agent has its answer already.
    *setup.designer.session.lock().unwrap() = None;
    assert_eq!(setup.relay().await, Ok(RelayOutcome::Starting));
    until(|| !setup.rig.reports.errors.lock().unwrap().is_empty()).await;
    assert_eq!(
        *setup.rig.reports.errors.lock().unwrap(),
        ["deliver_after_start"]
    );
    assert_eq!(setup.rig.pasted().len(), 1);

    // The same failure again is not.
    assert_eq!(setup.relay().await, Ok(RelayOutcome::Starting));
    until(|| setup.designer.asked.lock().unwrap().len() == 3).await;
    for _ in 0..50 {
        yield_now().await;
    }
    assert_eq!(setup.rig.reports.errors.lock().unwrap().len(), 1);
}
