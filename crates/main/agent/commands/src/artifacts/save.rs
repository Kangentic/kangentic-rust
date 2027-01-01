//! `handleArtifactSave`: saves an agent's files as a version of an artifact.

use std::sync::Arc;

use kangentic_artifacts::artifacts::design_roles::DesignRole;
use kangentic_artifacts::canvas::canvas_sheet::with_canvas_sheet;
use kangentic_artifacts::delivery::builds::build_turn_of;
use kangentic_artifacts::design_kit::without_unused_kit;
use kangentic_artifacts::store::{Content, ReplaceVersion, SaveVersionInput, SavedVersion};
use kangentic_shared_content::artifacts::local_artifacts::{
    clean_artifact_name, is_local_artifact_id,
};
use kangentic_shared_domain::js::trim;
use kangentic_shared_types::{LocalArtifactKind, Number};
use serde_json::json;

use super::{
    Announced, CARD_NAME_WORDS, Routing, announce_save, files_at_agent_path, folder_for_agent,
    long_card_name_refusal, routed, store_of, task_of,
};
use crate::context::CommandContext;
use crate::error::{Result, decline};
use crate::params::Params;
use crate::response::CommandResponse;
use crate::tasks::task_edit_note::{DesignSaveNoteInput, build_design_save_note};

/// A version as the open builds count it.
fn build_number(version: Number) -> Option<u32> {
    u32::try_from(version.as_i64()?).ok()
}

/// `noteSaveAfterLaneMoved`: tells the task's agent of a new version of a design that was drawn for another column.
fn note_save_after_lane_moved(
    context: &CommandContext,
    task_id: &str,
    saved: &SavedVersion,
) -> Result<()> {
    if context.caller.design_role != Some(DesignRole::Drawer) || saved.created || saved.replaced {
        return Ok(());
    }
    let SavedVersion {
        artifact, version, ..
    } = saved;
    let numbered = |number: Number| {
        artifact
            .versions
            .iter()
            .find(|entry| entry.number == number)
    };
    let drawn_in = numbered(Number::new(1.0)).and_then(|first| first.saved_in_lane.as_deref());
    let Some(drawn_in) = drawn_in.filter(|lane| !lane.is_empty()) else {
        return Ok(());
    };
    let (current, column) = {
        let database = context.database()?;
        let current = context.tasks(&database).get_by_id(task_id)?;
        let Some(current) = current.filter(|current| current.swimlane_id != drawn_in) else {
            return Ok(());
        };
        let column = context
            .swimlanes(&database)
            .get_by_id(&current.swimlane_id)?;
        (current, column.map(|column| column.name))
    };
    let note = build_design_save_note(&DesignSaveNoteInput {
        version: *version,
        artifact_name: &artifact.name,
        column: column.as_deref().unwrap_or("another column"),
        owner_notes: numbered(*version)
            .and_then(|version| version.prompt.as_deref())
            .unwrap_or_default(),
    });
    context.app.agents.note_edit(&current, &note)?;
    Ok(())
}

pub(crate) async fn save_artifact(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let source_path = params.text("path").map(trim).unwrap_or_default();
    if source_path.is_empty() {
        return decline(
            "Pass path: an .html file or any other single file, or a folder holding a canvas.json or an index.html.",
        );
    }
    let artifact_id = params
        .text("artifactId")
        .map(trim)
        .filter(|id| !id.is_empty());
    if let Some(artifact_id) = artifact_id
        && !is_local_artifact_id(artifact_id)
    {
        return decline(format!(
            "\"{artifact_id}\" is not an artifact id. kangentic_artifact_list names each artifact's id; omit artifactId to make a new artifact."
        ));
    }
    let name = params.text("name");
    if artifact_id.is_none() && name.is_none_or(|name| trim(name).is_empty()) {
        return decline(format!("A new artifact needs a name: {CARD_NAME_WORDS}."));
    }
    let too_long = name.and_then(clean_artifact_name);
    if let Some(refusal) = too_long.and_then(|name| long_card_name_refusal(&name)) {
        return decline(refusal);
    }
    let task = task_of(params, context)?;
    let store = store_of(context)?;
    let files = files_at_agent_path(context, source_path).await?;
    let files = without_unused_kit(with_canvas_sheet(files));
    let turn = build_turn_of(context.caller.session_id.as_deref(), |session_id| {
        context.app.agents.turn_started_at(session_id)
    });
    let builds = &context.app.artifacts.builds;
    let project_id = &context.project_id;
    let replace_version = artifact_id.map(|artifact_id| {
        let builds = Arc::clone(builds);
        let (project_id, task_id) = (project_id.clone(), task.id.clone());
        let (artifact_id, turn) = (artifact_id.to_owned(), turn.clone());
        let replaced = move || {
            let version = builds.version_for(&project_id, &task_id, &artifact_id, turn.as_ref());
            version.map(|version| Number::new(version.into()))
        };
        Arc::new(replaced) as ReplaceVersion
    });
    let saved = store
        .save_version(&SaveVersionInput {
            task_id: task.id.clone(),
            artifact_id: artifact_id.map(str::to_owned),
            name: name.map(str::to_owned),
            files,
            replace_version,
            saved_in_lane: Some(task.swimlane_id.clone()),
        })
        .await?;
    let SavedVersion {
        artifact,
        version,
        created,
        replaced,
        unchanged,
    } = &saved;
    if let Some(number) = build_number(*version) {
        builds.note_save(project_id, &task.id, &artifact.id, turn.as_ref(), number);
        if *replaced {
            let pictures = &context.app.artifacts.pictures;
            pictures.forget_version(project_id, &task.id, &artifact.id, number);
        }
    }
    let announced = Announced {
        artifact_id: &artifact.id,
        version: Some(*version),
        created: *created,
    };
    announce_save(&store, context, &task.id, announced).await;
    if let Err(error) = note_save_after_lane_moved(context, &task.id, &saved) {
        let reports = &context.app.reports;
        reports.report_artifacts(&error, "save_after_lane_moved", false);
    }

    let is_canvas = artifact.kind == LocalArtifactKind::Canvas;
    let what = if is_canvas { "canvas" } else { "page" };
    let (artifact_id, name) = (&artifact.id, &artifact.name);
    let lead = if *created {
        format!("Saved \"{name}\" as a new {what}, v1 (artifact {artifact_id}).")
    } else if *replaced {
        format!(
            "Saved over v{version} of \"{name}\" (artifact {artifact_id}), the version this turn is building."
        )
    } else {
        format!("Saved v{version} of \"{name}\" (artifact {artifact_id}).")
    };
    let check =
        "If you meant to change something, check that your files were written, then save again.";
    let same = match (*unchanged, *replaced) {
        (false, _) => String::new(),
        (true, true) => {
            format!(" Every file is the same as the save it replaced, so nothing changed. {check}")
        }
        (true, false) => format!(
            " Every file is the same as the version before it, so v{version} changes nothing. {check}"
        ),
    };
    let next = if turn.is_some() {
        format!(
            "Until your turn ends, or the owner's notes reach you, each save with artifactId {artifact_id} replaces v{version}; the first save after that makes a new version."
        )
    } else {
        format!("Pass artifactId {artifact_id} to save the next version.")
    };
    let folder = folder_for_agent(
        &store,
        context,
        &task.id,
        artifact_id,
        Content::Version(*version),
    )?;
    let response = CommandResponse::told(
        format!(
            "{lead}{same} It is in the project, in the task's Artifacts view, and was not published anywhere. {next}"
        ),
        json!({
            "artifactId": artifact_id,
            "version": version,
            "folder": folder,
            "location": context.app.paths.location(),
        }),
    );
    let routing = if is_canvas {
        Routing::SavedDesign
    } else {
        Routing::Usual
    };
    Ok(routed(context, routing, response))
}
