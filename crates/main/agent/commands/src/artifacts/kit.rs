//! `handleArtifactKit`: the app's styles and markup, for a drawing that looks like it.

use kangentic_artifacts::artifacts::drawing_folder::agent_run_folder_for;
use kangentic_artifacts::design_kit::{
    FRAGMENT_NAME, KitBuild, KitCapture, KitKey, KitPick, KitSource, choose_kit_to_copy,
    copied_kit_answer, copy_kit_into, kit_answer, kit_styles_bytes, list_kit_records,
    origin_kit_key, write_design_kit,
};
use kangentic_artifacts::error::ArtifactError;
use kangentic_artifacts::page_copy::MAX_KIT_FRAGMENTS;
use kangentic_artifacts::service::TaskDrawings;
use kangentic_design_serve::{NO_SERVE_LINE, ServeState, ServedBuild};
use serde_json::{Value, json};
use url::Url;

use super::{Routing, for_agent, place_of, routed, task_of};
use crate::context::{CapturedKit, CommandContext};
use crate::error::{Result, decline};
use crate::params::Params;
use crate::response::CommandResponse;

fn origin_of(url: &str) -> Option<String> {
    let url = Url::parse(url).ok()?;
    Some(url.origin().ascii_serialization())
}

/// `kitKeyFor`: which build a page is of.
fn kit_key(
    context: &CommandContext,
    url: &str,
    task_id: &str,
    served: Option<&ServedBuild>,
) -> (KitKey, KitSource) {
    let build_key = |build: &ServedBuild| KitKey {
        key: build.build_key.clone(),
        build: Some(KitBuild {
            commit: build.commit.clone(),
            dirty: build.dirty,
        }),
    };
    let origin = origin_of(url);
    let is_there = |build: &ServedBuild| origin.is_some() && origin_of(&build.url) == origin;
    if let Some(served) = served.filter(|build| is_there(build)) {
        let started_at = served.started_at.clone();
        return (build_key(served), KitSource::Served { started_at });
    }
    let builds = context.app.artifacts.served_builds.all();
    let other = builds
        .iter()
        .find(|build| build.task_id != task_id && is_there(build));
    if let Some(other) = other {
        return (build_key(other), KitSource::OtherTask);
    }
    let key = KitKey {
        key: origin_kit_key(url),
        build: None,
    };
    (key, KitSource::Origin)
}

/// The parts of the page to take. One without a name and a selector is left out.
fn picks_of(params: Params<'_>) -> Vec<KitPick> {
    let picks = params.given("picks").and_then(Value::as_array);
    let pick = |pick: &Value| {
        Some(KitPick {
            name: pick.get("name")?.as_str()?.to_owned(),
            selector: pick.get("selector")?.as_str()?.to_owned(),
        })
    };
    picks.into_iter().flatten().filter_map(pick).collect()
}

pub(crate) async fn take_kit(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let tools = &context.app.artifacts;
    let artifacts = &tools.actions.artifacts;
    let task = task_of(params, context)?;
    let picks = picks_of(params);
    if picks.len() > MAX_KIT_FRAGMENTS {
        return decline(format!(
            "Name at most {MAX_KIT_FRAGMENTS} fragments in one capture."
        ));
    }
    if let Some(pick) = picks
        .iter()
        .find(|pick| !FRAGMENT_NAME.is_match(&pick.name))
    {
        return decline(format!(
            "\"{}\" is not a fragment name. Use lowercase letters, digits and dashes, like \"task-card\".",
            pick.name
        ));
    }
    let place = place_of(context);
    let kit_files = artifacts.design_kit(&place)?;
    let kit_files = &*kit_files;
    let location = context.app.paths.location();
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a time in milliseconds is far below 2^53"
    )]
    let now_ms = context.now_ms() as i64;
    let served = tools.served_builds.of_task(&task.id);
    let served = served.filter(|build| build.state != ServeState::Failed);
    let folder_of = |drawn: &TaskDrawings| {
        let place = drawn.drawings.location();
        for_agent(context, place, drawn.folder.clone())
    };

    let detail = match context.caller.captured_kit.as_deref() {
        Some(CapturedKit::Read { url, kit }) => {
            let (key, source) = kit_key(context, url, &task.id, served.as_ref());
            let capture = KitCapture {
                url: url.clone(),
                kit: kit.clone(),
                picks,
            };
            let write = async {
                let written = write_design_kit(kit_files, &capture, &key, now_ms).await?;
                let drawn = artifacts.task_drawings(&place, &task)?;
                copy_kit_into(kit_files, &key.key, &*drawn.drawings, &drawn.folder).await?;
                Ok::<_, ArtifactError>((written, drawn))
            };
            let (written, sheet) = tokio::join!(
                tools.kit_locks.with(kit_files, write),
                artifacts.write_task_canvas_sheet(&place, &task)
            );
            let (written, drawn) = written?;
            sheet?;
            let drawing_folder = folder_of(&drawn);
            let response = CommandResponse::told(
                kit_answer(&written, &drawing_folder, &source, now_ms),
                json!({
                    "drawingFolder": drawing_folder,
                    "url": url,
                    "captured": true,
                    "kit": key.key,
                    "location": location,
                }),
            );
            return Ok(routed(context, Routing::Usual, response));
        }
        Some(CapturedKit::Failed { detail }) => Some(detail),
        None => None,
    };

    if let Some(served) = served
        .as_ref()
        .filter(|build| build.state == ServeState::Starting)
    {
        return decline(format!(
            "Kangentic is still starting this task's serve command at {}. Call kangentic_artifact_kit again in a moment: it opens the page in your browser once the build serves it.",
            served.url
        ));
    }
    let checkout = agent_run_folder_for(task.worktree_path.as_deref(), context.project_path());
    let copy = async {
        let records = list_kit_records(kit_files).await?;
        let served_key = served.as_ref().map(|build| build.build_key.as_str());
        let on_branch = |commit| context.app.branches.is_on_branch(checkout, commit);
        let Some(choice) = choose_kit_to_copy(&records, served_key, on_branch).await else {
            return Ok(None);
        };
        let drawn = artifacts.task_drawings(&place, &task)?;
        let key = &choice.record.key;
        copy_kit_into(kit_files, key, &*drawn.drawings, &drawn.folder).await?;
        let styles_bytes = kit_styles_bytes(kit_files, key).await;
        Ok::<_, ArtifactError>(Some((choice, drawn, styles_bytes)))
    };
    let Some((choice, drawn, styles_bytes)) = tools.kit_locks.with(kit_files, copy).await? else {
        let serves = tools
            .served_builds
            .has_serve_command(context.project_path());
        return decline(match detail {
            None if serves => {
                "Open the app's page in your browser first (kangentic_browser_open_pane)."
                    .to_owned()
            }
            Some(detail) if serves => detail.clone(),
            Some(detail) if !detail.is_empty() => format!("{NO_SERVE_LINE} {detail}"),
            _ => NO_SERVE_LINE.to_owned(),
        });
    };
    artifacts.write_task_canvas_sheet(&place, &task).await?;
    let drawing_folder = folder_of(&drawn);
    let response = CommandResponse::told(
        copied_kit_answer(&choice, &drawing_folder, styles_bytes, now_ms),
        json!({
            "drawingFolder": drawing_folder,
            "captured": false,
            "kit": choice.record.key,
            "onBranch": choice.on_branch,
            "location": location,
        }),
    );
    Ok(routed(context, Routing::Usual, response))
}
