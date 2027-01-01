//! `handleArtifactOriginal`: starts a design from the app as it is, or adds a screen of it to one.

use kangentic_agent_common::Platform;
use kangentic_artifacts::artifacts::drawing_folder::drawing_folder_for;
use kangentic_artifacts::canvas::canvas_manifest_file::listed_boards;
use kangentic_artifacts::originals::brought::OriginalInput;
use kangentic_artifacts::store::{ArtifactFileInput, Content, SaveOriginalInput};
use kangentic_shared_content::artifacts::canvas_manifest::{
    CANVAS_MANIFEST_FILE, MAX_BOARD_TITLE_LENGTH, PAGE_ENTRY_FILE,
};
use kangentic_shared_content::artifacts::local_artifacts::{UNNAMED_ORIGINAL, clean_artifact_name};
use kangentic_shared_domain::js::{stringify, trim};
use kangentic_shared_types::{LocalArtifactOriginalKind, Number, Task};
use serde_json::json;

use super::{
    Announced, Routing, announce_save, drawings_of, files_at_agent_path, folder_for_agent,
    for_agent, long_card_name_refusal, named_artifact, place_canvas_sheet, routed, store_of,
    task_of,
};
use crate::context::CommandContext;
use crate::error::{CommandError, Result, decline};
use crate::js::cut;
use crate::params::Params;
use crate::response::CommandResponse;

const SCREENSHOT_EXTENSIONS: [&str; 5] = [".png", ".jpg", ".jpeg", ".webp", ".gif"];
const MAX_BOARD_FILE_STEM: usize = 60;

/// `boardFileName`: the name of a board's file, from its title.
fn board_file_name(title: &str) -> String {
    let title = title.to_lowercase();
    let words = title
        .split(|character: char| !character.is_ascii_lowercase() && !character.is_ascii_digit());
    let words: Vec<&str> = words.filter(|word| !word.is_empty()).collect();
    let mut stem = words.join("-");
    // Only ASCII is left, so each character is one byte.
    stem.truncate(MAX_BOARD_FILE_STEM);
    let stem = stem.trim_end_matches('-');
    format!("{}.html", if stem.is_empty() { "screen" } else { stem })
}

/// `capturedPageOf`: the page of a capture, and how wide it was.
fn captured_page(captured: &OriginalInput) -> Result<(&[u8], Number)> {
    let file = |path: &str| {
        let file = captured.files.iter().find(|file| file.path == path);
        file.and_then(ArtifactFileInput::as_bytes)
    };
    let boards = listed_boards(file(CANVAS_MANIFEST_FILE));
    let page = file(PAGE_ENTRY_FILE).zip(boards.first().map(|board| board.width));
    page.ok_or_else(|| {
        CommandError::App("A pane capture came without its page or its width.".into())
    })
}

/// `captureBoardInto`: puts the page in the agent's browser into the drawing folder, as a board of a canvas it has.
async fn capture_board(
    params: Params<'_>,
    context: &CommandContext,
    task: &Task,
    captured: &OriginalInput,
) -> Result<CommandResponse> {
    let artifact = named_artifact(params, &store_of(context)?, task).await?;
    let given = params.text("name").and_then(clean_artifact_name);
    let title = cut(
        given.as_deref().unwrap_or(&captured.name),
        MAX_BOARD_TITLE_LENGTH,
    );
    let file_name = board_file_name(&title);
    let (page, width) = captured_page(captured)?;
    let drawn = drawings_of(context, task)?;
    let (drawings, folder) = (&drawn.drawings, &drawn.folder);
    let entries = drawings.list_dir(folder).await?.unwrap_or_default();
    if entries
        .iter()
        .any(|entry| entry.name.to_lowercase() == file_name)
    {
        return decline(format!(
            "The drawing folder already has {file_name}. Pass name: a different short title for this screen."
        ));
    }
    let file_path = drawings.join(&[folder, &file_name]);
    drawings.write_file(&file_path, page).await?;
    let file = for_agent(context, drawings.location(), file_path);
    let folder = for_agent(context, drawings.location(), folder.clone());
    let board = json!({ "file": file_name, "title": title, "width": width });
    let (name, id) = (&artifact.name, &artifact.id);
    let lines = [
        format!(
            "Saved the page in your browser as {file}. No artifact was made and nothing was saved to \"{name}\" yet."
        ),
        format!(
            "Add this board to the {CANVAS_MANIFEST_FILE} in {folder}: {}",
            stringify(&board)
        ),
        format!(
            "Change the copy as the design needs, then save the folder with kangentic_artifact_save and artifactId {id}."
        ),
    ];
    let data = json!({
        "artifactId": id,
        "file": file,
        "drawingFolder": folder,
        "board": board,
        "location": context.app.paths.location(),
    });
    Ok(CommandResponse::told(lines.join("\n"), data))
}

pub(crate) async fn save_original(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let source_path = params.text("path").map(trim).unwrap_or_default();
    let captured = context.caller.captured_original.as_deref();
    let into_artifact = params
        .text("artifactId")
        .is_some_and(|id| !trim(id).is_empty());
    if into_artifact && !source_path.is_empty() {
        return decline(
            "artifactId adds the page in your browser to that artifact's drawing, so it takes no path. A screenshot you already have is a file: copy it into the drawing folder yourself.",
        );
    }
    let extension = Platform::Windows.extname(source_path);
    let source = match (source_path, captured) {
        ("", None) => {
            return decline(
                "Open the app's page in your browser first (kangentic_browser_open_pane), or pass path to a screenshot of the app.",
            );
        }
        ("", captured) => captured,
        _ if !SCREENSHOT_EXTENSIONS.contains(&extension.to_lowercase().as_str()) => {
            return decline(
                "path must be a screenshot of the app: a .png, .jpg, .webp or .gif file. kangentic_artifact_save saves any other file.",
            );
        }
        _ => None,
    };
    let task = task_of(params, context)?;
    if let Some(captured) = source.filter(|_| into_artifact) {
        let answer = capture_board(params, context, &task, captured).await?;
        place_canvas_sheet(context, &task).await;
        return Ok(routed(context, Routing::SavedDesign, answer));
    }
    let store = store_of(context)?;
    let source = if let Some(captured) = source {
        captured.clone()
    } else {
        let base_name = Platform::Windows.basename(source_path);
        let name = clean_artifact_name(base_name.strip_suffix(extension).unwrap_or(base_name));
        let files = files_at_agent_path(context, source_path).await?;
        OriginalInput {
            captured: true,
            ..OriginalInput::new(
                name.unwrap_or_else(|| UNNAMED_ORIGINAL.to_owned()),
                LocalArtifactOriginalKind::Image,
                files,
            )
        }
    };
    let given = params.text("name").and_then(clean_artifact_name);
    let is_given = given.is_some();
    let name = given.unwrap_or(source.name);
    if let Some(refusal) = long_card_name_refusal(&name) {
        return decline(if is_given {
            refusal
        } else {
            format!("{refusal} Pass name.")
        });
    }
    let original = SaveOriginalInput {
        task_id: task.id.clone(),
        name,
        kind: source.kind,
        url: source.url,
        files: source.files,
        readable: source.readable,
        captured: source.captured,
        provisional: source.provisional,
    };
    let artifact = store.save_original(original).await?;
    let announced = Announced {
        artifact_id: &artifact.id,
        version: None,
        created: true,
    };
    announce_save(&store, context, &task.id, announced).await;
    place_canvas_sheet(context, &task).await;
    let folder = folder_for_agent(&store, context, &task.id, &artifact.id, Content::Original)?;
    let drawing_folder = context.app.paths.to_agent(&drawing_folder_for(
        context.app.platform,
        &task.id,
        task.worktree_path.as_deref(),
        context.project_path(),
    ));
    let (name, id) = (&artifact.name, &artifact.id);
    let lines = [
        format!(
            "Saved the Original of \"{name}\" (artifact {id}). It is in the project, in the task's Artifacts view, and was not published anywhere. Its files are in {folder}"
        ),
        format!(
            "Copy them to {drawing_folder}, change the copy, and save it with kangentic_artifact_save and artifactId {id}. The Original itself never changes."
        ),
    ];
    let data = json!({
        "artifactId": id,
        "folder": folder,
        "drawingFolder": drawing_folder,
        "location": context.app.paths.location(),
    });
    let response = CommandResponse::told(lines.join("\n"), data);
    Ok(routed(context, Routing::SavedDesign, response))
}
