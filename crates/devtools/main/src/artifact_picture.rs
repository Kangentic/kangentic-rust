//! The picture of a board of a saved artifact, for the recording of the web demo.

use std::sync::Arc;

use async_trait::async_trait;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use kangentic_artifacts::actions::{ArtifactActions, ArtifactScope};
use kangentic_artifacts::pictures::{
    ArtifactPictures, DrawnPicture, PictureFor, PicturePngs, PicturePurpose,
};
use kangentic_db_repositories::TaskRepository;
use kangentic_shared_content::artifacts::local_artifacts::{
    is_artifact_task_id, is_local_artifact_id,
};
use kangentic_shared_types::{LocalArtifact, Number, Project, ViewerVersionRef};
use serde::Serialize;
use serde_json::Value;

use crate::app_data::AppData;
use crate::blocking;
use crate::reply::{Reply, Unexpected};

/// A task whose artifacts are in the folder of its project.
#[derive(Debug, Clone, PartialEq)]
pub struct ArtifactTask {
    pub project: Project,
    pub task_id: String,
}

/// A PNG and its size in pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardPng {
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// The saved artifacts, and the hidden page that draws them.
#[async_trait]
pub trait ArtifactBoards: Send + Sync {
    /// `artifactStoreFor(place).get(taskId, artifactId)`
    async fn artifact(
        &self,
        task: &ArtifactTask,
        artifact_id: &str,
    ) -> Result<Option<LocalArtifact>, Unexpected>;

    /// The board as Copy image draws it, or `None` when it drew nothing.
    async fn board(
        &self,
        task: &ArtifactTask,
        artifact: &LocalArtifact,
        version: Number,
        board: Number,
    ) -> Result<Option<BoardPng>, Unexpected>;
}

/// The artifacts in the folder of a project, drawn in the viewer's hidden page.
pub struct SavedArtifactBoards {
    pub actions: ArtifactActions,
    pub pictures: Arc<ArtifactPictures>,
    pub pngs: Arc<PicturePngs>,
}

#[async_trait]
impl ArtifactBoards for SavedArtifactBoards {
    async fn artifact(
        &self,
        task: &ArtifactTask,
        artifact_id: &str,
    ) -> Result<Option<LocalArtifact>, Unexpected> {
        let artifacts = &self.actions.artifacts;
        let store = artifacts.store(&artifacts.place_of(&task.project));
        let store = store.map_err(Unexpected::from)?;
        store
            .get(&task.task_id, artifact_id)
            .await
            .map_err(Unexpected::from)
    }

    async fn board(
        &self,
        task: &ArtifactTask,
        artifact: &LocalArtifact,
        version: Number,
        board: Number,
    ) -> Result<Option<BoardPng>, Unexpected> {
        // The viewer has no board past what this holds, so it would draw nothing.
        let Some(board) = board.as_i64().and_then(|board| u32::try_from(board).ok()) else {
            return Ok(None);
        };
        let scope = ArtifactScope {
            project_id: task.project.id.clone(),
            task_id: task.task_id.clone(),
            place: self.actions.artifacts.place_of(&task.project),
        };
        let url = self.actions.served_viewer_url(&scope, &artifact.id);
        let version = ViewerVersionRef::Number(version);
        let drawn =
            self.pictures
                .picture(artifact, url, &version, board, PictureFor::Copy, None, None);
        let Some(DrawnPicture { image, .. }) = drawn.await.map_err(Unexpected::from)? else {
            return Ok(None);
        };
        let png = self.pngs.png(&image, PicturePurpose::Copy);
        Ok(Some(BoardPng {
            png: png.await.map_err(Unexpected::from)?,
            width: image.width,
            height: image.height,
        }))
    }
}

#[derive(Serialize)]
struct Picture {
    png: String,
    width: u32,
    height: u32,
}

/// What a caller asked for, once every part of it is sound.
struct Asked {
    project_id: String,
    task_id: String,
    artifact_id: String,
    version: Number,
    board: Number,
}

/// `wholeNumber(body, key, least)`
fn whole(body: &Value, key: &str, least: f64) -> Result<Number, Reply> {
    let number = body.get(key).and_then(Value::as_f64);
    let whole = number.filter(|number| number.fract() == 0.0 && *number >= least);
    whole.map(Number::new).ok_or_else(|| {
        let detail = format!("Provide \"{key}\" as a whole number from {least}.");
        Reply::error(400, "missing-field", &detail)
    })
}

impl Asked {
    fn read(body: &Value) -> Result<Self, Reply> {
        let text = |key: &str| body.get(key).and_then(Value::as_str);
        let task_id = text("taskId").filter(|id| is_artifact_task_id(id));
        let artifact_id = text("artifactId").filter(|id| is_local_artifact_id(id));
        let (Some(project_id), Some(task_id), Some(artifact_id)) =
            (text("projectId"), task_id, artifact_id)
        else {
            let detail = "Provide \"projectId\", \"taskId\" and \"artifactId\".";
            return Err(Reply::error(400, "missing-field", detail));
        };
        Ok(Self {
            project_id: project_id.to_owned(),
            task_id: task_id.to_owned(),
            artifact_id: artifact_id.to_owned(),
            version: whole(body, "version", 1.0)?,
            board: whole(body, "board", 0.0)?,
        })
    }

    /// The registry first: the id names a file, and one the app does not know never reaches the disk.
    fn task(&self, data: &AppData) -> Result<ArtifactTask, Reply> {
        let project_id = &self.project_id;
        let unknown = || Reply::error(404, "unknown-project", &format!("No project {project_id}."));
        let project = data.with_projects(|projects| projects.get_by_id(project_id));
        let project = project.map_err(Unexpected::from)?.ok_or_else(unknown)?;
        let database = data.databases.existing_project(project_id);
        let database = database.map_err(Unexpected::from)?.ok_or_else(unknown)?;
        let task = TaskRepository::new(&database, &*data.stamps).get_by_id(&self.task_id);
        if task.map_err(Unexpected::from)?.is_none() {
            let detail = format!("Project {project_id} has no task {}.", self.task_id);
            return Err(Reply::error(404, "unknown-task", &detail));
        }
        Ok(ArtifactTask {
            project,
            task_id: self.task_id.clone(),
        })
    }
}

/// `POST /artifact-picture` with `{ projectId, taskId, artifactId, version, board }`. It reads any project, so
/// the server asks it only while unsafe operations are allowed.
///
/// # Errors
/// With the reply that says what is missing or what failed.
pub async fn respond_artifact_picture(
    body: &Value,
    app: Option<(AppData, Arc<dyn ArtifactBoards>)>,
) -> Result<Reply, Reply> {
    let Some((data, boards)) = app else {
        let detail = "The app has not finished starting.";
        return Err(Reply::error(503, "no-ipc-context", detail));
    };
    let asked = Arc::new(Asked::read(body)?);
    let looked_up = Arc::clone(&asked);
    let task = blocking(move || looked_up.task(&data)).await?;

    let (version, board) = (asked.version, asked.board);
    let artifact = boards.artifact(&task, &asked.artifact_id).await?;
    let listed = artifact.filter(|artifact| {
        artifact
            .versions
            .iter()
            .any(|entry| entry.number == version)
    });
    let Some(artifact) = listed else {
        let (task_id, artifact_id) = (&asked.task_id, &asked.artifact_id);
        let detail = format!("Task {task_id} has no v{version} of artifact {artifact_id}.");
        return Err(Reply::error(404, "unknown-artifact", &detail));
    };
    let Some(picture) = boards.board(&task, &artifact, version, board).await? else {
        let detail = format!("Board {board} of v{version} drew no picture.");
        return Err(Reply::error(422, "not-drawn", &detail));
    };
    Ok(Reply::ok(&Picture {
        png: STANDARD.encode(&picture.png),
        width: picture.width,
        height: picture.height,
    }))
}
