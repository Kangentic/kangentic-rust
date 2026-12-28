//! The pages and canvases a task has on this computer: `local-artifacts-store.ts`.

use indexmap::IndexMap;
use kangentic_i18n::compare_text;
use kangentic_shared_content::artifacts::local_artifacts::{latest_version, link_key};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{
    ArtifactBuildEndedEvent, ArtifactImportFileInput, ArtifactImportProgress, ArtifactLinkCopy,
    ArtifactPublishEndedEvent, ArtifactPublishing, ArtifactSendInput, ArtifactSendResult,
    ArtifactSendResultOutcome, LocalArtifact, LocalArtifactsChangedEvent, Number, ViewerVersionRef,
};
use serde::{Serialize, Serializer};

use crate::handle::{handle, state};
use crate::ids::IdWindow;
use crate::open::ArtifactNotesDraft;
use crate::window::Answer;
use crate::{ById, Running, Shared, put, take_out};

/// What the artifacts need besides [`IdWindow`]. Each is `localArtifacts.<name>` of the main process.
pub trait LocalArtifactsWindow: IdWindow {
    /// `list`
    fn list_artifacts(&self, task_id: &str, project_id: &str) -> Answer<Vec<LocalArtifact>>;
    /// `publishing`
    fn publishing_artifacts(
        &self,
        task_id: &str,
        project_id: &str,
    ) -> Answer<Vec<ArtifactPublishing>>;
    /// `deleteVersion`
    fn delete_artifact_version(
        &self,
        task_id: &str,
        artifact_id: &str,
        version: Number,
        project_id: &str,
    ) -> Answer<()>;
    /// `deletePreviousVersions`
    fn delete_previous_artifact_versions(
        &self,
        task_id: &str,
        artifact_id: &str,
        version: Number,
        project_id: &str,
    ) -> Answer<()>;
    /// `delete`
    fn delete_artifact(&self, task_id: &str, artifact_id: &str, project_id: &str) -> Answer<()>;
    /// `newCanvas`
    fn new_canvas(&self, task_id: &str, project_id: &str) -> Answer<LocalArtifact>;
    /// `still`
    fn artifact_still(
        &self,
        task_id: &str,
        artifact_id: &str,
        project_id: &str,
        version: Option<&ViewerVersionRef>,
    ) -> Answer<Option<String>>;
    /// `send`
    fn send_artifact_notes(
        &self,
        task_id: &str,
        input: &ArtifactSendInput,
        project_id: &str,
    ) -> Answer<ArtifactSendResult>;
    /// `importFile`
    fn import_artifact(
        &self,
        task_id: &str,
        input: &ArtifactImportFileInput,
        project_id: &str,
    ) -> Answer<LocalArtifact>;
    /// `cancelImport`
    fn cancel_artifact_import(&self, import_id: &str, project_id: &str) -> Answer<()>;
    /// `snapshotOriginal`
    fn copy_artifact_link(
        &self,
        task_id: &str,
        url: &str,
        project_id: &str,
    ) -> Answer<ArtifactLinkCopy>;
    /// `retakeOriginal`
    fn retake_artifact_original(
        &self,
        task_id: &str,
        artifact_id: &str,
        project_id: &str,
    ) -> Answer<()>;
    /// `publish`
    fn publish_artifact(
        &self,
        task_id: &str,
        artifact_id: &str,
        version: Number,
        project_id: &str,
    ) -> Answer<()>;
}

/// The artifacts of one task.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskLocalArtifacts {
    pub project_id: String,
    pub task_id: String,
    /// The newest first. `None` until the first list came.
    pub artifacts: Option<Vec<LocalArtifact>>,
    /// Whether the last list could not be read. What was there stays.
    pub failed: bool,
}

/// The picture of an artifact.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactStill {
    /// Which save it is of.
    pub saved_at: String,
    /// `None` when that save cannot be drawn.
    pub data_url: Option<String>,
}

/// The agent works on the notes it was sent.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactBuilding {
    pub session_id: String,
    pub artifact_id: String,
    /// The newest version when the notes went.
    pub latest_at_send: Option<Number>,
    pub started_at: i64,
}

/// Notes on their way to the agent.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactSendOnItsWay {
    pub id: String,
    pub note_ids: Vec<String>,
    /// The marks that stay drawn until the picture of them is taken.
    pub picturing: Option<Shared<ArtifactNotesDraft>>,
}

/// A dropped file on its way in.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactImport {
    pub import_id: String,
    pub file_name: String,
    pub sent_bytes: Number,
    pub total_bytes: Option<Number>,
    pub canceled: bool,
}

/// How far the copy of a link is.
#[derive(Debug, Clone, Serialize)]
#[serde(
    tag = "status",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
pub enum ArtifactLinkCopyState {
    Copying {
        /// Whether the live page shows when the copy cannot be opened.
        shows_live: bool,
    },
    Saved {
        artifact_id: String,
    },
    Unopened {
        shows_live: bool,
    },
    Failed {
        #[serde(serialize_with = "message_of")]
        error: CaughtError,
    },
}

fn message_of<S: Serializer>(error: &CaughtError, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&error.message)
}

/// Why a file did not come in.
#[derive(Debug, Clone, thiserror::Error)]
pub enum ArtifactImportError {
    /// The person stopped it, so there is nothing to tell them.
    #[error("The import was canceled.")]
    Canceled,
    #[error("{}", .0.message)]
    Failed(CaughtError),
}

/// Names a task in the maps of [`LocalArtifactsState`].
#[must_use]
pub fn local_artifacts_key(project_id: &str, task_id: &str) -> String {
    format!("{project_id}:{task_id}")
}

/// Names an artifact in `sends`, `retaking` and `publishing`.
#[must_use]
pub fn artifact_send_key(project_id: &str, task_id: &str, artifact_id: &str) -> String {
    format!("{project_id}:{task_id}:{artifact_id}")
}

/// Names a link in `link_copies`, however its address is written.
#[must_use]
pub fn artifact_link_copy_key(project_id: &str, task_id: &str, url: &str) -> String {
    format!("{project_id}:{task_id}:{}", link_key(url))
}

/// Names a picture in `stills`: the artifact's own, or one version's.
#[must_use]
pub fn artifact_still_key(
    project_id: &str,
    artifact: &LocalArtifact,
    version: Option<&ViewerVersionRef>,
) -> String {
    let card = artifact_send_key(project_id, &artifact.task_id, &artifact.id);
    version.map_or_else(
        || card.clone(),
        |version| format!("{card}:{}", version_text(version)),
    )
}

fn version_text(version: &ViewerVersionRef) -> String {
    match version {
        ViewerVersionRef::Number(number) => number.to_string(),
        ViewerVersionRef::Original(_) => "original".to_owned(),
    }
}

/// Which save a picture shows.
fn shown_save(artifact: &LocalArtifact, asked: Option<&ViewerVersionRef>) -> String {
    let number = match asked {
        Some(ViewerVersionRef::Number(number)) => Some(*number),
        Some(ViewerVersionRef::Original(_)) => None,
        None => latest_version(artifact),
    };
    let (shown, saved_at) = match number {
        Some(number) => {
            let version = artifact
                .versions
                .iter()
                .find(|version| version.number == number);
            (number.to_string(), version.map(|version| &version.saved_at))
        }
        None => (
            "original".to_owned(),
            artifact
                .original
                .as_ref()
                .map(|original| &original.saved_at),
        ),
    };
    format!("{shown}:{}", saved_at.map_or("", String::as_str))
}

fn newest_first(artifacts: &mut [LocalArtifact]) {
    artifacts.sort_by(|left, right| compare_text(&right.updated_at, &left.updated_at));
}

state! {
    /// The local artifacts of the tasks that are shown.
    LocalArtifactsState,
    /// The parts of [`LocalArtifactsState`].
    LocalArtifactsField {
        /// By [`local_artifacts_key`].
        by_key: ById<Shared<TaskLocalArtifacts>> = ByKey "byKey",
        /// Counts the lists asked for each task, so that only the newest answer counts.
        request_numbers: ById<u64> = RequestNumbers "requestNumbers",
        /// By [`local_artifacts_key`].
        building: ById<ArtifactBuilding> = Building "building",
        /// Ends of a build that came before the answer to its send, by [`local_artifacts_key`].
        build_ends_ahead: ById<ArtifactBuildEndedEvent> = BuildEndsAhead "buildEndsAhead",
        /// By [`artifact_send_key`].
        sends: ById<Vec<ArtifactSendOnItsWay>> = Sends "sends",
        /// By [`artifact_still_key`].
        stills: ById<ArtifactStill> = Stills "stills",
        /// By [`local_artifacts_key`].
        imports: ById<ArtifactImport> = Imports "imports",
        /// By [`artifact_link_copy_key`].
        link_copies: ById<ArtifactLinkCopyState> = LinkCopies "linkCopies",
        /// The originals that are read again, by [`artifact_send_key`]. Each holds `true`.
        retaking: ById<bool> = Retaking "retaking",
        /// Those to read once more after that.
        retake_again: ById<bool> = RetakeAgain "retakeAgain",
        /// The version that is being published, by [`artifact_send_key`].
        publishing: ById<Number> = Publishing "publishing",
    }
}

impl LocalArtifactsState {
    /// Forgets a task nobody shows any more.
    pub fn forget_task(&mut self, project_id: &str, task_id: &str) {
        take_out(&mut self.by_key, &local_artifacts_key(project_id, task_id));
    }

    pub fn begin_send(&mut self, key: &str, send: ArtifactSendOnItsWay) {
        self.sends
            .change(|sends| sends.entry(key.to_owned()).or_default().push(send));
    }

    /// The picture of the marks is taken, so they need not stay drawn.
    pub fn end_send_picture(&mut self, key: &str, send_id: &str) {
        self.sends.change(|sends| {
            for send in sends.entry(key.to_owned()).or_default() {
                if send.id == send_id {
                    send.picturing = None;
                }
            }
        });
    }

    pub fn end_send(&mut self, key: &str, send_id: &str) {
        self.sends.change(|sends| {
            let left = sends.get_mut(key).map(|sends| {
                sends.retain(|send| send.id != send_id);
                sends.len()
            });
            if left == Some(0) {
                sends.shift_remove(key);
            }
        });
    }

    pub fn end_building(&mut self, project_id: &str, task_id: &str) {
        take_out(
            &mut self.building,
            &local_artifacts_key(project_id, task_id),
        );
    }

    /// The agent's turn on the notes is over.
    pub fn apply_build_ended(&mut self, event: &ArtifactBuildEndedEvent) {
        let key = local_artifacts_key(&event.project_id, &event.task_id);
        match self.building.get(&key) {
            None => put(&mut self.build_ends_ahead, &key, event.clone()),
            Some(current)
                if current.session_id == event.session_id
                    && current.artifact_id == event.artifact_id =>
            {
                take_out(&mut self.building, &key);
            }
            Some(_) => {}
        }
    }

    /// `localArtifacts.onImportProgress`: how much of a file is in.
    pub fn apply_import_progress(&mut self, progress: &ArtifactImportProgress) {
        let place = self
            .imports
            .values()
            .position(|import| import.import_id == progress.import_id);
        if let Some(place) = place {
            self.imports.change(|imports| {
                imports[place].sent_bytes = progress.sent_bytes;
                imports[place].total_bytes = Some(progress.total_bytes);
            });
        }
    }

    pub fn apply_publish_ended(&mut self, event: &ArtifactPublishEndedEvent) {
        let key = artifact_send_key(&event.project_id, &event.task_id, &event.artifact_id);
        self.end_publishing(&key, event.version);
    }

    /// Leaves a newer one of the same artifact running.
    fn end_publishing(&mut self, key: &str, version: Number) {
        if self.publishing.get(key) == Some(&version) {
            take_out(&mut self.publishing, key);
        }
    }

    /// Puts an artifact in the list of its task. A list that was asked for before this does not count.
    fn put_artifact(&mut self, key: &str, artifact: &LocalArtifact) {
        let Some(held) = self.by_key.get(key) else {
            return;
        };
        let Some(artifacts) = &held.artifacts else {
            return;
        };
        let others = artifacts.iter().filter(|entry| entry.id != artifact.id);
        let mut artifacts: Vec<LocalArtifact> = others.chain([artifact]).cloned().collect();
        newest_first(&mut artifacts);
        let held = held.with(|held| held.artifacts = Some(artifacts));
        put(&mut self.by_key, key, held);
        self.request_numbers
            .change(|numbers| *numbers.entry(key.to_owned()).or_default() += 1);
    }
}

/// The publishing of one task as the main process has it, and of the others as it was.
fn with_task_publishing(
    publishing: &IndexMap<String, Number>,
    task_key: &str,
    running: Vec<ArtifactPublishing>,
) -> ById<Number> {
    let of_task = format!("{task_key}:");
    let others = publishing
        .iter()
        .filter(|(key, _)| !key.starts_with(&of_task));
    let others = others.map(|(key, version)| (key.clone(), *version));
    let running = running
        .into_iter()
        .map(|entry| (format!("{of_task}{}", entry.artifact_id), entry.version));
    Shared::new(others.chain(running).collect())
}

handle! {
    /// The local artifacts.
    LocalArtifacts: LocalArtifactsState, LocalArtifactsField, LocalArtifactsWindow, ()
}

impl LocalArtifacts {
    /// Lists the artifacts of a task.
    pub fn fetch_task(&self, project_id: &str, task_id: &str) -> Running<()> {
        let key = local_artifacts_key(project_id, task_id);
        let request = self
            .get()
            .request_numbers
            .get(&key)
            .copied()
            .unwrap_or_default()
            + 1;
        self.set(|state| {
            put(&mut state.request_numbers, &key, request);
            if !state.by_key.contains_key(&key) {
                let empty = TaskLocalArtifacts {
                    project_id: project_id.to_owned(),
                    task_id: task_id.to_owned(),
                    artifacts: None,
                    failed: false,
                };
                put(&mut state.by_key, &key, empty.into());
            }
        });
        let publishing = self.window().publishing_artifacts(task_id, project_id);
        let this = self.clone();
        let publishing = self.start(async move {
            let report = |error| {
                this.window()
                    .report_failure("local-artifacts", "publishing", &error)
            };
            publishing.await.map_err(report).ok()
        });
        let list = self.window().list_artifacts(task_id, project_id);
        let this = self.clone();
        self.start(async move {
            let artifacts = match list.await {
                Ok(mut artifacts) => {
                    newest_first(&mut artifacts);
                    Some(artifacts)
                }
                Err(error) => {
                    this.window()
                        .report_failure("local-artifacts", "list", &error);
                    None
                }
            };
            let running = publishing.await;
            this.set(|state| {
                let Some(previous) = state.by_key.get(&key) else {
                    return;
                };
                if state.request_numbers.get(&key) != Some(&request) {
                    return;
                }
                let task = previous.with(|task| {
                    task.failed = artifacts.is_none();
                    if artifacts.is_some() {
                        task.artifacts = artifacts;
                    }
                });
                put(&mut state.by_key, &key, task);
                if let Some(running) = running {
                    state.publishing = with_task_publishing(&state.publishing, &key, running);
                }
            });
        })
    }

    /// Lists every task it holds again.
    pub fn load_known_tasks(&self) -> Running<()> {
        let known = self.get().by_key.clone();
        let lists: Vec<Running<()>> = known
            .values()
            .map(|task| self.fetch_task(&task.project_id, &task.task_id))
            .collect();
        self.start(async move {
            futures_util::future::join_all(lists).await;
        })
    }

    /// Something about a task's artifacts changed. One that nobody shows is not listed.
    pub fn apply_changed(&self, event: &LocalArtifactsChangedEvent) {
        self.list_again(&event.project_id, &event.task_id);
    }

    fn list_again(&self, project_id: &str, task_id: &str) {
        if self
            .get()
            .by_key
            .contains_key(&local_artifacts_key(project_id, task_id))
        {
            drop(self.fetch_task(project_id, task_id));
        }
    }

    /// Puts an artifact the main process just made in the list, and reads the list again.
    fn keep(&self, project_id: &str, task_id: &str, artifact: &LocalArtifact) {
        self.set(|state| state.put_artifact(&local_artifacts_key(project_id, task_id), artifact));
        self.list_again(project_id, task_id);
    }

    pub fn delete_version(
        &self,
        project_id: &str,
        task_id: &str,
        artifact_id: &str,
        version: Number,
    ) -> Running<Result<(), CaughtError>> {
        self.start(
            self.window()
                .delete_artifact_version(task_id, artifact_id, version, project_id),
        )
    }

    /// Deletes the versions before this one.
    pub fn delete_previous_versions(
        &self,
        project_id: &str,
        task_id: &str,
        artifact_id: &str,
        version: Number,
    ) -> Running<Result<(), CaughtError>> {
        self.start(self.window().delete_previous_artifact_versions(
            task_id,
            artifact_id,
            version,
            project_id,
        ))
    }

    pub fn delete_artifact(
        &self,
        project_id: &str,
        task_id: &str,
        artifact_id: &str,
    ) -> Running<Result<(), CaughtError>> {
        self.start(
            self.window()
                .delete_artifact(task_id, artifact_id, project_id),
        )
    }

    pub fn new_canvas(
        &self,
        project_id: &str,
        task_id: &str,
    ) -> Running<Result<LocalArtifact, CaughtError>> {
        let made = self.window().new_canvas(task_id, project_id);
        let (this, project_id, task_id) = (self.clone(), project_id.to_owned(), task_id.to_owned());
        self.start(async move {
            let artifact = made.await?;
            this.keep(&project_id, &task_id, &artifact);
            Ok(artifact)
        })
    }

    /// Draws the picture of an artifact, once for each save.
    pub fn load_still(
        &self,
        project_id: &str,
        artifact: &LocalArtifact,
        version: Option<ViewerVersionRef>,
    ) -> Running<()> {
        let version = version.as_ref();
        let key = artifact_still_key(project_id, artifact, version);
        let saved_at = shown_save(artifact, version);
        let held = self
            .get()
            .stills
            .get(&key)
            .is_some_and(|still| still.saved_at == saved_at);
        let asked = (!held).then(|| {
            self.window()
                .artifact_still(&artifact.task_id, &artifact.id, project_id, version)
        });
        let this = self.clone();
        self.start(async move {
            let Some(asked) = asked else { return };
            // A picture that cannot be drawn is kept as none, so that it is not asked for again.
            let data_url = asked.await.ok().flatten();
            this.set(|state| {
                put(
                    &mut state.stills,
                    &key,
                    ArtifactStill { saved_at, data_url },
                )
            });
        })
    }

    /// Sends the notes to the agent.
    pub fn send(
        &self,
        project_id: &str,
        task_id: &str,
        input: &ArtifactSendInput,
    ) -> Running<Result<ArtifactSendResult, CaughtError>> {
        let key = local_artifacts_key(project_id, task_id);
        let artifact_id = input.artifact_id.clone();
        let latest_at_send = self.get().by_key.get(&key).and_then(|task| {
            let mut artifacts = task.artifacts.iter().flatten();
            latest_version(artifacts.find(|artifact| artifact.id == artifact_id)?)
        });
        self.set(|state| take_out(&mut state.build_ends_ahead, &key));
        let sent = self
            .window()
            .send_artifact_notes(task_id, input, project_id);
        let this = self.clone();
        self.start(async move {
            let result = sent.await?;
            let session_id = result.session_id.clone().filter(|id| !id.is_empty());
            let (ArtifactSendResultOutcome::Sent, Some(session_id)) = (result.outcome, session_id)
            else {
                return Ok(result);
            };
            let started_at = this.window().now();
            this.set(|state| {
                let building = ArtifactBuilding {
                    session_id: session_id.clone(),
                    artifact_id: artifact_id.clone(),
                    latest_at_send,
                    started_at,
                };
                put(&mut state.building, &key, building);
            });
            // A short turn can end before the answer says that it began.
            let ended = this.get().build_ends_ahead.get(&key).cloned();
            if let Some(ended) = ended
                && ended.session_id == session_id
                && ended.artifact_id == artifact_id
            {
                this.set(|state| {
                    take_out(&mut state.build_ends_ahead, &key);
                    state.apply_build_ended(&ended);
                });
            }
            Ok(result)
        })
    }

    /// Brings a dropped file in. One with a path tells how far it is, and can be stopped.
    pub fn import_file(
        &self,
        project_id: &str,
        task_id: &str,
        input: ArtifactImportFileInput,
    ) -> Running<Result<LocalArtifact, ArtifactImportError>> {
        let key = local_artifacts_key(project_id, task_id);
        let (input, import_id) = match input {
            ArtifactImportFileInput::SourcePath {
                file_name,
                source_path,
                ..
            } => {
                let import_id = self.window().new_id();
                let import = ArtifactImport {
                    import_id: import_id.clone(),
                    file_name: file_name.clone(),
                    sent_bytes: 0.into(),
                    total_bytes: None,
                    canceled: false,
                };
                self.set(|state| put(&mut state.imports, &key, import));
                let input = ArtifactImportFileInput::SourcePath {
                    file_name,
                    source_path,
                    import_id: Some(import_id.clone()),
                };
                (input, Some(import_id))
            }
            data @ ArtifactImportFileInput::DataBase64 { .. } => (data, None),
        };
        let imported = self.window().import_artifact(task_id, &input, project_id);
        let (this, project_id, task_id) = (self.clone(), project_id.to_owned(), task_id.to_owned());
        self.start(async move {
            let outcome = imported.await;
            if let Ok(artifact) = &outcome {
                this.keep(&project_id, &task_id, artifact);
            }
            // A newer import of the same task has taken the place of this one.
            let running = this.get().imports.get(&key).cloned();
            let running = running.filter(|import| Some(&import.import_id) == import_id.as_ref());
            if running.is_some() {
                this.set(|state| take_out(&mut state.imports, &key));
            }
            outcome.map_err(|error| {
                if running.is_some_and(|import| import.canceled) {
                    ArtifactImportError::Canceled
                } else {
                    ArtifactImportError::Failed(error)
                }
            })
        })
    }

    /// Stops the import that runs for a task.
    pub fn cancel_import(
        &self,
        project_id: &str,
        task_id: &str,
    ) -> Running<Result<(), CaughtError>> {
        let key = local_artifacts_key(project_id, task_id);
        let running = self.get().imports.get(&key).cloned();
        let asked = running.filter(|import| !import.canceled).map(|running| {
            let import_id = running.import_id.clone();
            let canceled = ArtifactImport {
                canceled: true,
                ..running
            };
            self.set(|state| put(&mut state.imports, &key, canceled));
            self.window().cancel_artifact_import(&import_id, project_id)
        });
        self.start(async move {
            match asked {
                Some(asked) => asked.await,
                None => Ok(()),
            }
        })
    }

    /// Saves a copy of a link. `None` when that link is being copied already.
    pub fn copy_link(
        &self,
        project_id: &str,
        task_id: &str,
        url: &str,
        shows_live: bool,
    ) -> Running<Option<ArtifactLinkCopyState>> {
        let key = artifact_link_copy_key(project_id, task_id, url);
        let running = self.get().link_copies.get(&key).cloned();
        let copying = |shows_live| {
            self.set(|state| {
                put(
                    &mut state.link_copies,
                    &key,
                    ArtifactLinkCopyState::Copying { shows_live },
                );
            });
        };
        if let Some(ArtifactLinkCopyState::Copying { shows_live: showed }) = running {
            if shows_live && !showed {
                copying(true);
            }
            return self.start(async { None });
        }
        copying(shows_live);
        let copy = self.window().copy_artifact_link(task_id, url, project_id);
        let (this, project_id, task_id) = (self.clone(), project_id.to_owned(), task_id.to_owned());
        self.start(async move {
            let mut saved = None;
            let ended = match copy.await {
                Ok(ArtifactLinkCopy::Saved { artifact }) => {
                    let artifact_id = artifact.id.clone();
                    saved = Some(artifact);
                    ArtifactLinkCopyState::Saved { artifact_id }
                }
                Ok(ArtifactLinkCopy::Unopened) => {
                    // The link may have been opened again meanwhile.
                    let shows_live = match this.get().link_copies.get(&key) {
                        Some(ArtifactLinkCopyState::Copying { shows_live }) => *shows_live,
                        _ => shows_live,
                    };
                    ArtifactLinkCopyState::Unopened { shows_live }
                }
                Err(error) => ArtifactLinkCopyState::Failed { error },
            };
            // One change, so that no screen sees a saved copy the list does not have.
            this.set(|state| {
                if let Some(saved) = &saved {
                    state.put_artifact(&local_artifacts_key(&project_id, &task_id), saved);
                }
                put(&mut state.link_copies, &key, ended.clone());
            });
            if saved.is_some() {
                this.list_again(&project_id, &task_id);
            }
            Some(ended)
        })
    }

    /// Publishes a version. [`LocalArtifactsState::apply_publish_ended`] tells when it is over.
    pub fn publish(
        &self,
        project_id: &str,
        task_id: &str,
        artifact_id: &str,
        version: Number,
    ) -> Running<Result<(), CaughtError>> {
        let key = artifact_send_key(project_id, task_id, artifact_id);
        self.set(|state| put(&mut state.publishing, &key, version));
        let asked = self
            .window()
            .publish_artifact(task_id, artifact_id, version, project_id);
        let this = self.clone();
        self.start(async move {
            let outcome = asked.await;
            if outcome.is_err() {
                this.set(|state| state.end_publishing(&key, version));
            }
            outcome
        })
    }

    /// Reads the original again. Asked for while that runs, it is read once more afterwards.
    pub fn retake_original(
        &self,
        project_id: &str,
        task_id: &str,
        artifact_id: &str,
    ) -> Running<()> {
        let key = artifact_send_key(project_id, task_id, artifact_id);
        let (this, project_id) = (self.clone(), project_id.to_owned());
        let (task_id, artifact_id) = (task_id.to_owned(), artifact_id.to_owned());
        self.start(async move {
            if this.get().retaking.contains_key(&key) {
                this.set(|state| put(&mut state.retake_again, &key, true));
                return;
            }
            this.set(|state| put(&mut state.retaking, &key, true));
            loop {
                let taken =
                    this.window()
                        .retake_artifact_original(&task_id, &artifact_id, &project_id);
                if let Err(error) = taken.await {
                    this.window()
                        .report_failure("local-artifacts", "retake-original", &error);
                }
                if !this.get().retake_again.contains_key(&key) {
                    break;
                }
                this.set(|state| take_out(&mut state.retake_again, &key));
            }
            this.set(|state| take_out(&mut state.retaking, &key));
        })
    }
}
