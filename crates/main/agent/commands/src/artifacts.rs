//! The artifacts agents save and draw: `artifact-commands.ts`.

pub(super) mod artifact_params;
mod changes;
pub(super) mod design_guide;
mod kit;
mod notes;
mod original;
mod picture;
mod read;
mod save;

use kangentic_app_access::PartError;
use kangentic_artifacts::artifacts::design_roles::artifact_routing_line;
use kangentic_artifacts::artifacts::view_state::save_artifacts_open;
use kangentic_artifacts::files::source_files::{read_host_source, read_local_source};
use kangentic_artifacts::service::{ArtifactPlace, TaskDrawings, host_unavailable_refusal};
use kangentic_artifacts::store::{ArtifactFileInput, Content, LocalArtifactStore};
use kangentic_remote_hosts::files::host_paths::AgentPaths;
use kangentic_shared_content::artifacts::local_artifacts::{is_local_artifact_id, latest_version};
use kangentic_shared_domain::js::{first_units, length, trim};
use kangentic_shared_types::{
    LocalArtifact, LocalArtifactsChangedEvent, Number, Swimlane, SwimlaneRole, Task, ValueLocation,
};
use serde_json::{Value, json};

pub(crate) use self::changes::{delete_artifact, open_artifact, rename_artifact};
pub(crate) use self::kit::take_kit;
pub(crate) use self::notes::relay_notes;
pub(crate) use self::original::save_original;
pub(crate) use self::picture::take_picture;
pub(crate) use self::read::{list_artifacts, read_artifact};
pub(crate) use self::save::save_artifact;
use crate::context::CommandContext;
use crate::error::{CommandError, Result, artifact_refusal, decline};
use crate::params::Params;
use crate::response::CommandResponse;
use crate::tasks::task_resolver::resolve_task;

/// What is said about designs at the end of an answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Routing {
    Usual,
    /// A design was saved, which is said more firmly.
    SavedDesign,
    /// The answer says it already.
    Said,
}

/// The end of `answering`: adds who draws a design.
fn routed(
    context: &CommandContext,
    routing: Routing,
    mut response: CommandResponse,
) -> CommandResponse {
    let saved_design = routing == Routing::SavedDesign;
    if routing == Routing::Said {
        return response;
    }
    if let Some(message) = &mut response.message
        && let Some(line) = artifact_routing_line(context.caller.design_role, saved_design)
    {
        if saved_design {
            let session = short_session(context);
            tracing::info!("[ARTIFACTS] design saved by the task's agent (session {session})");
        }
        *message = format!("{message}\n{line}");
    }
    response
}

/// The start of the id of the session that calls, for the log.
pub(crate) fn short_session(context: &CommandContext) -> &str {
    first_units(context.caller.session_id.as_deref().unwrap_or("none"), 8)
}

fn place_of(context: &CommandContext) -> ArtifactPlace {
    let artifacts = &context.app.artifacts.actions.artifacts;
    artifacts.place_with(context.project_path(), context.app.paths.clone())
}

/// `storeOf`
pub(crate) fn store_of(context: &CommandContext) -> Result<LocalArtifactStore, PartError> {
    let artifacts = &context.app.artifacts.actions.artifacts;
    artifacts.store(&place_of(context))
}

/// Puts the canvas sheet in the task's drawing folder. The agent can draw without it.
async fn place_canvas_sheet(context: &CommandContext, task: &Task) {
    let artifacts = &context.app.artifacts.actions.artifacts;
    let written = artifacts
        .write_task_canvas_sheet(&place_of(context), task)
        .await;
    if let Err(error) = written {
        let reports = &context.app.reports;
        reports.report_artifacts(&failure(error), "canvas_sheet", true);
    }
}

/// An error that is reported, a refusal too.
fn failure(error: PartError) -> CommandError {
    match error {
        PartError::Refused(message) => CommandError::Refused(message),
        error @ PartError::Failed(_) => CommandError::App(Box::new(error)),
    }
}

/// `taskOf`: the task an agent names, or its own.
pub(crate) fn task_of(params: Params<'_>, context: &CommandContext) -> Result<Task> {
    let named = params
        .text("taskId")
        .map(trim)
        .filter(|reference| !reference.is_empty());
    let own = context
        .caller
        .task_id
        .as_deref()
        .filter(|id| !id.is_empty());
    let Some(reference) = named.or(own) else {
        return decline(
            "This session belongs to no task. Pass taskId (a task id or #number) to say whose artifact this is.",
        );
    };
    let database = context.database()?;
    match resolve_task(&context.tasks(&database), reference)? {
        Some(task) => Ok(task),
        None => decline(format!(
            "No task {reference} on this board. kangentic_find_task finds one by title."
        )),
    }
}

fn lane_of(context: &CommandContext, task: &Task) -> Result<Option<Swimlane>> {
    let database = context.database()?;
    Ok(context.swimlanes(&database).get_by_id(&task.swimlane_id)?)
}

/// `namedArtifact`
async fn named_artifact(
    params: Params<'_>,
    store: &LocalArtifactStore,
    task: &Task,
) -> Result<LocalArtifact> {
    let artifact_id = params.text("artifactId").map(trim).unwrap_or_default();
    if !is_local_artifact_id(artifact_id) {
        return decline("Pass artifactId. kangentic_artifact_list names each artifact's id.");
    }
    match store.get(&task.id, artifact_id).await? {
        Some(artifact) => Ok(artifact),
        None => decline(no_artifact(task, artifact_id)),
    }
}

fn no_artifact(task: &Task, artifact_id: &str) -> String {
    format!(
        "Task #{} has no artifact {artifact_id}. kangentic_artifact_list names its artifacts.",
        task.display_id
    )
}

fn has_version(artifact: &LocalArtifact, number: Number) -> bool {
    artifact
        .versions
        .iter()
        .any(|version| version.number == number)
}

/// `versionOf`: the version an agent asks for, or the latest one.
fn version_of(artifact: &LocalArtifact, asked: Option<&Value>) -> Result<Content> {
    let name = &artifact.name;
    match asked {
        Some(Value::String(text)) if text == "original" => match artifact.original {
            Some(_) => Ok(Content::Original),
            None => decline(format!("\"{name}\" has no Original.")),
        },
        Some(Value::Number(number)) => {
            let number = Number::new(number.as_f64().unwrap_or(f64::NAN));
            if has_version(artifact, number) {
                Ok(Content::Version(number))
            } else {
                decline(no_version(artifact, number))
            }
        }
        None | Some(Value::Null) => match latest_version(artifact) {
            Some(latest) => Ok(Content::Version(latest)),
            None if artifact.original.is_some() => Ok(Content::Original),
            None => decline(format!("\"{name}\" has nothing saved yet.")),
        },
        Some(_) => decline(
            "Pass version as a version number, or \"original\". Omit it for the latest version.",
        ),
    }
}

fn no_version(artifact: &LocalArtifact, number: Number) -> String {
    let versions = version_line(artifact);
    format!("\"{}\" has no v{number}. It has {versions}.", artifact.name)
}

fn version_label(version: Content) -> String {
    match version {
        Content::Original => "the Original".to_owned(),
        Content::Version(number) => format!("v{number}"),
    }
}

/// The version as an answer has it.
fn version_value(version: Content) -> Value {
    match version {
        Content::Original => json!("original"),
        Content::Version(number) => json!(number),
    }
}

fn version_line(artifact: &LocalArtifact) -> String {
    let versions = artifact.versions.iter();
    let versions: Vec<_> = versions
        .map(|version| {
            format!(
                "v{} ({} bytes, {})",
                version.number, version.bytes, version.saved_at
            )
        })
        .collect();
    if versions.is_empty() {
        "no versions yet".to_owned()
    } else {
        versions.join(", ")
    }
}

/// `folderForAgent`: where the agent finds the files of a version.
fn folder_for_agent(
    store: &LocalArtifactStore,
    context: &CommandContext,
    task_id: &str,
    artifact_id: &str,
    version: Content,
) -> Result<String> {
    let folder = store.content_folder(task_id, artifact_id, version)?;
    Ok(for_agent(context, store.location(), folder))
}

/// A path of a folder that is on the host, or on this computer, as the agent has it.
fn for_agent(context: &CommandContext, location: ValueLocation, path: String) -> String {
    as_the_agent_has(&context.app.paths, location, path)
}

fn as_the_agent_has(paths: &AgentPaths, location: ValueLocation, path: String) -> String {
    match location {
        ValueLocation::Host => path,
        ValueLocation::Local => paths.to_agent(&path),
    }
}

/// `taskDrawingsFor`
fn drawings_of(context: &CommandContext, task: &Task) -> Result<TaskDrawings> {
    let artifacts = &context.app.artifacts.actions.artifacts;
    Ok(artifacts.task_drawings(&place_of(context), task)?)
}

/// `filesAtAgentPath`: a file or folder where the agent works.
async fn files_at_agent_path(
    context: &CommandContext,
    source_path: &str,
) -> Result<Vec<ArtifactFileInput>, PartError> {
    let tools = &context.app.artifacts;
    if context.app.paths.host_id.is_none() {
        return read_local_source(&tools.disk, &tools.conversions, source_path).await;
    }
    let access = place_of(context).host_access();
    let access = access.ok_or_else(host_unavailable_refusal)?;
    read_host_source(&*access, &tools.conversions, source_path).await
}

/// What a save, a rename or a delete tells the board.
struct Announced<'a> {
    artifact_id: &'a str,
    version: Option<Number>,
    created: bool,
}

/// `announceSave`: brings the task's index in step, opens the view on its first artifact and tells the windows. The
/// save stands when the index fails.
async fn announce_save(
    store: &LocalArtifactStore,
    context: &CommandContext,
    task_id: &str,
    saved: Announced<'_>,
) {
    let mut opens = false;
    if let Err(error) = index_save(store, context, task_id, &saved, &mut opens).await {
        context
            .app
            .reports
            .report_artifacts(&error, "index_after_save", false);
    }
    emit_changed(
        context,
        LocalArtifactsChangedEvent {
            project_id: context.project_id.clone(),
            task_id: task_id.to_owned(),
            artifact_id: Some(saved.artifact_id.to_owned()),
            version: saved.version,
            closes: None,
            opens: opens.then_some(true),
            shows: None,
        },
    );
}

fn emit_changed(context: &CommandContext, event: LocalArtifactsChangedEvent) {
    context
        .app
        .artifacts
        .actions
        .artifacts
        .changed()
        .emit(&event);
}

async fn index_save(
    store: &LocalArtifactStore,
    context: &CommandContext,
    task_id: &str,
    saved: &Announced<'_>,
    opens: &mut bool,
) -> Result<()> {
    let tools = &context.app.artifacts;
    let artifacts = &tools.actions.artifacts;
    let refreshed = artifacts.refresh_index(store, &tools.index, task_id).await;
    let held = refreshed.map_err(failure)?.artifacts.len();
    let updated = {
        let database = context.database()?;
        let tasks = context.tasks(&database);
        let in_to_do = match tasks.get_by_id(task_id)? {
            Some(saving) => {
                let lane = context
                    .swimlanes(&database)
                    .get_by_id(&saving.swimlane_id)?;
                lane.is_some_and(|lane| lane.role == Some(SwimlaneRole::Todo.into()))
            }
            None => false,
        };
        *opens = saved.created && held == 1 && !in_to_do;
        if *opens {
            save_artifacts_open(&tasks, task_id, saved.artifact_id).map_err(failure)?;
        }
        tasks.get_by_id(task_id)?
    };
    if let Some(updated) = updated {
        context.app.task_changes.pull_request_changed(&updated);
    }
    Ok(())
}

/// A longer name does not fit on the card.
const MAX_CARD_NAME_LENGTH: usize = 40;
const CARD_NAME_WORDS: &str =
    "two to four words a person finds it by on the card, like \"Card links review\"";

/// `longCardNameRefusal`
fn long_card_name_refusal(name: &str) -> Option<String> {
    (length(name) > MAX_CARD_NAME_LENGTH).then(|| {
        format!(
            "\"{name}\" is too long for the card. Name it in {CARD_NAME_WORDS}, {MAX_CARD_NAME_LENGTH} characters at most. The page keeps its own heading."
        )
    })
}

/// `localArtifactsMoveRefusal`: why a task may not move to another project. `None` when it may, or is not there.
///
/// # Errors
/// When the task or its artifacts cannot be read.
pub async fn local_artifacts_move_refusal(
    task_reference: &str,
    context: &CommandContext,
) -> Result<Option<String>, CommandError> {
    let task = {
        let database = context.database()?;
        resolve_task(&context.tasks(&database), task_reference)?
    };
    let Some(Task { id, display_id, .. }) = task else {
        return Ok(None);
    };
    let artifacts = async { store_of(context)?.list(&id).await };
    match artifacts.await {
        Ok(artifacts) if artifacts.is_empty() => Ok(None),
        Ok(_) => Ok(Some(format!(
            "Task #{display_id} has local artifacts, which cannot move to another project. Keep the task here, or ask the owner to delete its artifacts first."
        ))),
        Err(error) => match artifact_refusal(&error) {
            Some(refusal) => Ok(Some(format!(
                "Task #{display_id}'s local artifacts could not be checked, so it was not moved: {refusal}"
            ))),
            None => Err(error.into()),
        },
    }
}

#[cfg(test)]
mod failure_tests {
    use super::*;

    /// A refusal that turned into a failure would be reported as a defect of the app.
    #[test]
    fn a_refusal_stays_a_refusal_with_its_words() {
        let refused = failure(PartError::Refused("Not on this host.".to_owned()));
        assert!(
            matches!(&refused, CommandError::Refused(message) if message == "Not on this host."),
            "{refused:?}"
        );
    }
}

#[cfg(test)]
mod tests {
    use kangentic_agent_common::Platform;
    use kangentic_shared_types::{ProjectRemote, ValueLocation};

    use super::{AgentPaths, as_the_agent_has};

    #[test]
    fn a_folder_that_is_on_the_host_is_named_as_it_is() {
        let remote = ProjectRemote {
            host_id: "host-1".to_owned(),
            path: "/home/dev/app".to_owned(),
        };
        let paths = AgentPaths::for_project("/repos/app", Some(&remote), Platform::Linux);
        let named = |location, path: &str| as_the_agent_has(&paths, location, path.to_owned());
        let here = "/repos/app/.kangentic/drawings/task-1";
        assert_eq!(named(ValueLocation::Host, here), here);
        assert_eq!(
            named(ValueLocation::Local, here),
            "/home/dev/app/.kangentic/drawings/task-1"
        );
    }
}
