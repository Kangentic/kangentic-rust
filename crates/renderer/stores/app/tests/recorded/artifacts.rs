//! The local artifacts.

use kangentic_shared_types::{
    ArtifactImportFileInput, ArtifactLinkCopy, ArtifactPublishing, ArtifactSendInput,
    ArtifactSendResult, LocalArtifact, LocalArtifactsChangedEvent, Number, ViewerVersionRef,
};
use kangentic_ui_stores::Shared;
use kangentic_ui_stores::local_artifacts::{ArtifactSendOnItsWay, LocalArtifactsWindow};
use kangentic_ui_stores::open::ArtifactNotesDraft;
use kangentic_ui_stores::window::Answer;
use serde_json::{Value, json};

use crate::fake_window::FakeWindow;
use crate::play::{Arguments, Gave, later, nothing, or_error, read};
use crate::recorded;
use crate::stage::Stage;

recorded! {
    local_artifacts "local-artifacts",
}

fn send_of(given: &Value) -> ArtifactSendOnItsWay {
    let picturing: Option<ArtifactNotesDraft> = read(given["picturing"].clone());
    ArtifactSendOnItsWay {
        id: read(given["id"].clone()),
        note_ids: read(given["noteIds"].clone()),
        picturing: picturing.map(Shared::new),
    }
}

pub fn act(stage: &Stage, name: &str, given: &Arguments) -> Option<Gave> {
    let store = &stage.local_artifacts;
    if name == "localArtifacts.onImportProgress" {
        return Some(nothing(
            store.set(|state| state.apply_import_progress(&given.at(0))),
        ));
    }
    let name = name.strip_prefix("localArtifacts.")?;
    Some(match name {
        "fetchTask" => later(store.fetch_task(given.text(0), given.text(1))),
        "loadKnownTasks" => later(store.load_known_tasks()),
        "applyChanged" => nothing(store.apply_changed(&given.at::<LocalArtifactsChangedEvent>(0))),
        "forgetTask" => nothing(store.set(|state| state.forget_task(given.text(0), given.text(1)))),
        "deleteVersion" => {
            or_error(store.delete_version(given.text(0), given.text(1), given.text(2), given.at(3)))
        }
        "deletePreviousVersions" => or_error(store.delete_previous_versions(
            given.text(0),
            given.text(1),
            given.text(2),
            given.at(3),
        )),
        "deleteArtifact" => {
            or_error(store.delete_artifact(given.text(0), given.text(1), given.text(2)))
        }
        "newCanvas" => or_error(store.new_canvas(given.text(0), given.text(1))),
        "loadStill" => later(store.load_still(given.text(0), &given.at(1), given.at(2))),
        "send" => or_error(store.send(given.text(0), given.text(1), &given.at(2))),
        "endBuilding" => {
            nothing(store.set(|state| state.end_building(given.text(0), given.text(1))))
        }
        "applyBuildEnded" => nothing(store.set(|state| state.apply_build_ended(&given.at(0)))),
        "beginSend" => {
            nothing(store.set(|state| state.begin_send(given.text(0), send_of(&given.at(1)))))
        }
        "endSendPicture" => {
            nothing(store.set(|state| state.end_send_picture(given.text(0), given.text(1))))
        }
        "endSend" => nothing(store.set(|state| state.end_send(given.text(0), given.text(1)))),
        "importFile" => {
            let work = store.import_file(given.text(0), given.text(1), given.at(2));
            Gave::Later(Box::pin(async {
                let imported = work.await;
                imported
                    .map(|artifact| json!(artifact))
                    .map_err(|error| error.to_string())
            }))
        }
        "cancelImport" => or_error(store.cancel_import(given.text(0), given.text(1))),
        "copyLink" => {
            later(store.copy_link(given.text(0), given.text(1), given.text(2), given.flag(3)))
        }
        "publish" => {
            or_error(store.publish(given.text(0), given.text(1), given.text(2), given.at(3)))
        }
        "applyPublishEnded" => nothing(store.set(|state| state.apply_publish_ended(&given.at(0)))),
        "retakeOriginal" => {
            later(store.retake_original(given.text(0), given.text(1), given.text(2)))
        }
        _ => return None,
    })
}

impl LocalArtifactsWindow for FakeWindow {
    fn list_artifacts(&self, task_id: &str, project_id: &str) -> Answer<Vec<LocalArtifact>> {
        self.call(
            "localArtifacts.list",
            vec![json!(task_id), json!(project_id)],
        )
    }

    fn publishing_artifacts(
        &self,
        task_id: &str,
        project_id: &str,
    ) -> Answer<Vec<ArtifactPublishing>> {
        self.call(
            "localArtifacts.publishing",
            vec![json!(task_id), json!(project_id)],
        )
    }

    fn delete_artifact_version(
        &self,
        task_id: &str,
        artifact_id: &str,
        version: Number,
        project_id: &str,
    ) -> Answer<()> {
        let arguments = vec![
            json!(task_id),
            json!(artifact_id),
            json!(version),
            json!(project_id),
        ];
        self.call("localArtifacts.deleteVersion", arguments)
    }

    fn delete_previous_artifact_versions(
        &self,
        task_id: &str,
        artifact_id: &str,
        version: Number,
        project_id: &str,
    ) -> Answer<()> {
        let arguments = vec![
            json!(task_id),
            json!(artifact_id),
            json!(version),
            json!(project_id),
        ];
        self.call("localArtifacts.deletePreviousVersions", arguments)
    }

    fn delete_artifact(&self, task_id: &str, artifact_id: &str, project_id: &str) -> Answer<()> {
        let arguments = vec![json!(task_id), json!(artifact_id), json!(project_id)];
        self.call("localArtifacts.delete", arguments)
    }

    fn new_canvas(&self, task_id: &str, project_id: &str) -> Answer<LocalArtifact> {
        self.call(
            "localArtifacts.newCanvas",
            vec![json!(task_id), json!(project_id)],
        )
    }

    fn artifact_still(
        &self,
        task_id: &str,
        artifact_id: &str,
        project_id: &str,
        version: Option<&ViewerVersionRef>,
    ) -> Answer<Option<String>> {
        let arguments = vec![
            json!(task_id),
            json!(artifact_id),
            json!(project_id),
            json!(version),
        ];
        self.call("localArtifacts.still", arguments)
    }

    fn send_artifact_notes(
        &self,
        task_id: &str,
        input: &ArtifactSendInput,
        project_id: &str,
    ) -> Answer<ArtifactSendResult> {
        let arguments = vec![json!(task_id), json!(input), json!(project_id)];
        self.call("localArtifacts.send", arguments)
    }

    fn import_artifact(
        &self,
        task_id: &str,
        input: &ArtifactImportFileInput,
        project_id: &str,
    ) -> Answer<LocalArtifact> {
        let arguments = vec![json!(task_id), json!(input), json!(project_id)];
        self.call("localArtifacts.importFile", arguments)
    }

    fn cancel_artifact_import(&self, import_id: &str, project_id: &str) -> Answer<()> {
        self.call(
            "localArtifacts.cancelImport",
            vec![json!(import_id), json!(project_id)],
        )
    }

    fn copy_artifact_link(
        &self,
        task_id: &str,
        url: &str,
        project_id: &str,
    ) -> Answer<ArtifactLinkCopy> {
        let arguments = vec![json!(task_id), json!(url), json!(project_id)];
        self.call("localArtifacts.snapshotOriginal", arguments)
    }

    fn retake_artifact_original(
        &self,
        task_id: &str,
        artifact_id: &str,
        project_id: &str,
    ) -> Answer<()> {
        let arguments = vec![json!(task_id), json!(artifact_id), json!(project_id)];
        self.call("localArtifacts.retakeOriginal", arguments)
    }

    fn publish_artifact(
        &self,
        task_id: &str,
        artifact_id: &str,
        version: Number,
        project_id: &str,
    ) -> Answer<()> {
        let arguments = vec![
            json!(task_id),
            json!(artifact_id),
            json!(version),
            json!(project_id),
        ];
        self.call("localArtifacts.publish", arguments)
    }
}
