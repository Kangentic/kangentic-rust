//! Renames, deletes and shows an artifact.

use futures_util::future::join;
use kangentic_artifacts::actions::{ArtifactRemoval, ArtifactRemoved, ArtifactScope};
use kangentic_artifacts::artifacts::view_state::save_artifacts_open;
use kangentic_shared_content::artifacts::local_artifacts::clean_artifact_name;
use kangentic_shared_types::{
    LocalArtifactsChangedEvent, LocalArtifactsChangedEventShows, Number, OrUnknown, SwimlaneRole,
    ViewerVersionRef, ViewerVersionRefOriginal,
};
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::{
    Announced, CARD_NAME_WORDS, Content, Routing, announce_save, emit_changed, has_version,
    lane_of, long_card_name_refusal, named_artifact, no_artifact, no_version, place_of, routed,
    store_of, task_of, version_label, version_of, version_value,
};
use crate::context::CommandContext;
use crate::error::{Result, decline};
use crate::params::Params;
use crate::response::CommandResponse;

/// `handleArtifactRename`
pub(crate) async fn rename_artifact(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let Some(name) = params.text("name").and_then(clean_artifact_name) else {
        return decline(format!("Pass name: {CARD_NAME_WORDS}."));
    };
    if let Some(refusal) = long_card_name_refusal(&name) {
        return decline(refusal);
    }
    let task = task_of(params, context)?;
    let store = store_of(context)?;
    let artifact = named_artifact(params, &store, &task).await?;
    let Some(renamed) = store.rename(&task.id, &artifact.id, &name).await? else {
        return decline(no_artifact(&task, &artifact.id));
    };
    let announced = Announced {
        artifact_id: &renamed.id,
        version: None,
        created: false,
    };
    announce_save(&store, context, &task.id, announced).await;
    let response = CommandResponse::told(
        format!(
            "Renamed \"{}\" to \"{}\" (artifact {}). Its versions did not change.",
            artifact.name, renamed.name, renamed.id
        ),
        json!({ "artifactId": renamed.id, "name": renamed.name }),
    );
    Ok(routed(context, Routing::Usual, response))
}

/// `isVersionNumber`
fn version_number(value: &Value) -> Option<Number> {
    let number = value.as_f64()?;
    (number.fract() == 0.0 && number >= 1.0).then(|| Number::new(number))
}

/// `handleArtifactDelete`
pub(crate) async fn delete_artifact(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let (version, older_than) = (params.value("version"), params.value("olderThan"));
    if version.is_some() && older_than.is_some() {
        return decline("Pass version or olderThan, not both.");
    }
    let checked = |given: Option<&Value>, refusal| match given.map(version_number) {
        Some(None) => decline(refusal),
        number => Ok(number.flatten()),
    };
    let version = checked(
        version,
        "version is a version number. Omit version and olderThan to delete the whole artifact.",
    )?;
    let older_than = checked(
        older_than,
        "olderThan is a version number: every version before it goes.",
    )?;
    let task = task_of(params, context)?;
    let store = store_of(context)?;
    let artifact = named_artifact(params, &store, &task).await?;
    let (id, name) = (&artifact.id, &artifact.name);
    if let Some(missing) = version
        .or(older_than)
        .filter(|number| !has_version(&artifact, *number))
    {
        return decline(no_version(&artifact, missing));
    }
    let removal = match (version, older_than) {
        (Some(version), _) => {
            if artifact.versions.len() == 1 && artifact.original.is_none() {
                return decline(format!(
                    "v{version} is all \"{name}\" holds. Omit version to delete the whole artifact."
                ));
            }
            ArtifactRemoval::Version(version)
        }
        (None, Some(before)) => ArtifactRemoval::Before(before),
        (None, None) => ArtifactRemoval::Artifact,
    };
    let scope = ArtifactScope {
        project_id: context.project_id.clone(),
        task_id: task.id.clone(),
        place: place_of(context),
    };
    // The board is told inside the task's lock. That part stays on this thread, and the delete waits for it.
    let (deleted, is_deleted) = oneshot::channel();
    let (told, is_told) = oneshot::channel::<()>();
    let after = async move {
        if deleted.send(()).is_ok() {
            let _ = is_told.await;
        }
        Ok(())
    };
    let actions = &context.app.artifacts.actions;
    let remove = actions.remove_parts(&scope, &store, id, removal, after);
    let tell = async {
        if is_deleted.await.is_ok() {
            let announced = Announced {
                artifact_id: id,
                version: None,
                created: false,
            };
            announce_save(&store, context, &task.id, announced).await;
            let _ = told.send(());
        }
    };
    let (removed, ()) = join(remove, tell).await;
    let response = match removed? {
        ArtifactRemoved::Artifact => {
            let what = if artifact.original.is_some() {
                "every version and its Original"
            } else {
                "every version"
            };
            CommandResponse::told(
                format!("Deleted \"{name}\" (artifact {id}): {what}. This cannot be undone."),
                json!({ "artifactId": id, "deleted": "artifact" }),
            )
        }
        ArtifactRemoved::Versions(numbers) if numbers.is_empty() => {
            let before =
                older_than.map_or_else(|| "undefined".to_owned(), |number| number.to_string());
            CommandResponse::told(
                format!("\"{name}\" has no version before v{before}, so nothing was deleted."),
                json!({ "artifactId": id, "deleted": [] }),
            )
        }
        ArtifactRemoved::Versions(numbers) => {
            let versions: Vec<_> = numbers.iter().map(|number| format!("v{number}")).collect();
            CommandResponse::told(
                format!(
                    "Deleted {} of \"{name}\" (artifact {id}). This cannot be undone, and those numbers are never used again.",
                    versions.join(", ")
                ),
                json!({ "artifactId": id, "deleted": numbers }),
            )
        }
    };
    Ok(routed(context, Routing::Usual, response))
}

/// `handleArtifactOpen`: the task's window shows the artifact, now or when it opens.
pub(crate) async fn open_artifact(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let task = task_of(params, context)?;
    let number = task.display_id;
    let lane = lane_of(context, &task)?;
    let runs_no_agent = |role| matches!(role, Some(SwimlaneRole::Todo | SwimlaneRole::Done));
    if let Some(lane) =
        lane.filter(|lane| runs_no_agent(lane.role.as_ref().and_then(OrUnknown::known)))
    {
        return decline(format!(
            "Task #{number} is in {}, which runs no agent, so nothing switches its window to the Artifacts view. The owner opens its artifacts from the Artifacts chip on its card. Tell the owner which artifact to look at instead.",
            lane.name
        ));
    }
    let store = store_of(context)?;
    let artifact = named_artifact(params, &store, &task).await?;
    let version = match params.value("version") {
        Some(asked) => Some(version_of(&artifact, Some(asked))?),
        None => None,
    };
    {
        let database = context.database()?;
        save_artifacts_open(&context.tasks(&database), &task.id, &artifact.id)?;
    }
    emit_changed(
        context,
        LocalArtifactsChangedEvent {
            project_id: context.project_id.clone(),
            task_id: task.id.clone(),
            artifact_id: Some(artifact.id.clone()),
            version: None,
            closes: None,
            opens: None,
            shows: Some(LocalArtifactsChangedEventShows {
                version: version.map(shown_version),
            }),
        },
    );
    let shown = version.map_or_else(|| "its newest version".to_owned(), version_label);
    let response = CommandResponse::told(
        format!(
            "Task #{number}'s window shows \"{}\" ({shown}) in its Artifacts view: now if the owner has the task open, else when they next open it. No window was opened or brought forward.",
            artifact.name
        ),
        json!({ "artifactId": artifact.id, "version": version.map(version_value) }),
    );
    Ok(routed(context, Routing::Usual, response))
}

/// The version as the viewer names it.
pub(super) const fn shown_version(version: Content) -> ViewerVersionRef {
    match version {
        Content::Original => ViewerVersionRef::Original(ViewerVersionRefOriginal::Original),
        Content::Version(number) => ViewerVersionRef::Number(number),
    }
}
