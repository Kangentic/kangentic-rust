//! What a task's artifacts are, and where their files are: `handleArtifactList` and `handleArtifactRead`.

use std::sync::LazyLock;

use futures_util::future::try_join_all;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_artifacts::artifacts::design_roles::read_routing_line;
use kangentic_artifacts::canvas::canvas_manifest_file::listed_boards;
use kangentic_artifacts::originals::file::READABLE_COPY_FILE;
use kangentic_artifacts::store::{Content, LocalArtifactStore};
use kangentic_shared_content::artifacts::canvas_manifest::{
    CANVAS_MANIFEST_FILE, CanvasBoard, PAGE_ENTRY_FILE, board_letter,
};
use kangentic_shared_content::artifacts::local_artifacts::latest_version;
use kangentic_shared_domain::js::{join_spaces, length, trim, trim_end};
use kangentic_shared_types::{
    ArtifactNoteSender, LocalArtifact, LocalArtifactKind, LocalArtifactOriginalKind,
    LocalArtifactVersion,
};
use serde_json::{Value, json};

use super::{
    Routing, folder_for_agent, named_artifact, routed, store_of, task_of, version_label,
    version_of, version_value,
};
use crate::context::CommandContext;
use crate::error::Result;
use crate::js::cut;
use crate::params::Params;
use crate::response::CommandResponse;

const LISTED_NOTE_CHARS: usize = 80;

/// What stands behind a note that the task's agent passed on.
const fn relayed_mark(relayed: bool) -> &'static str {
    if relayed {
        " (from the task's agent)"
    } else {
        ""
    }
}

/// `versionNotes`: the notes behind a version, and whether the task's agent passed each on.
fn version_notes(version: &LocalArtifactVersion) -> impl Iterator<Item = (&str, bool)> {
    let notes = version.prompt.iter().flatten().enumerate();
    notes.map(|(index, text)| {
        let from = version
            .prompt_from
            .as_ref()
            .and_then(|from| from.get(index));
        let relayed = from.is_some_and(|from| *from == ArtifactNoteSender::TaskAgent);
        (trim(text), relayed)
    })
}

/// `cutNote`: a note on one line, cut at a word.
fn cut_note(text: &str) -> String {
    let flat = join_spaces(text);
    if length(&flat) <= LISTED_NOTE_CHARS {
        return flat;
    }
    let kept = cut(&flat, LISTED_NOTE_CHARS);
    let words = kept.rfind(' ').map(|space| &kept[..space]);
    let words = words.filter(|words| length(words) > LISTED_NOTE_CHARS / 2);
    format!("{}...", trim_end(words.unwrap_or(&kept)))
}

fn listed_version_line(artifact: &LocalArtifact) -> String {
    if artifact.versions.is_empty() {
        return "no versions yet".to_owned();
    }
    let versions = artifact.versions.iter().map(|version| {
        let notes = version_notes(version)
            .map(|(text, relayed)| format!("\"{}\"{}", cut_note(text), relayed_mark(relayed)));
        let notes: Vec<String> = notes.collect();
        let noted = if notes.is_empty() {
            String::new()
        } else {
            format!(", notes {}", notes.join(", "))
        };
        let LocalArtifactVersion {
            number,
            bytes,
            saved_at,
            ..
        } = version;
        format!("v{number} ({bytes} bytes, {saved_at}{noted})")
    });
    versions.collect::<Vec<_>>().join(", ")
}

fn read_note_lines(version: &LocalArtifactVersion) -> Vec<String> {
    let notes = version_notes(version).enumerate();
    let notes = notes
        .map(|(index, (text, relayed))| format!("{}. {text}{}", index + 1, relayed_mark(relayed)));
    let mut lines: Vec<String> = notes.collect();
    if !lines.is_empty() {
        let head = format!("The owner's notes behind v{}:", version.number);
        lines.insert(0, head);
    }
    lines
}

/// The boards that the `canvas.json` of a version lists.
pub(super) async fn boards_in(
    store: &LocalArtifactStore,
    artifact: &LocalArtifact,
    version: Content,
) -> Result<Vec<CanvasBoard>> {
    let manifest = store.read_file(
        &artifact.task_id,
        &artifact.id,
        version,
        CANVAS_MANIFEST_FILE,
    );
    Ok(listed_boards(manifest.await?.as_deref()))
}

/// `originalKind`: a word for what an Original is.
async fn original_kind(store: &LocalArtifactStore, artifact: &LocalArtifact) -> Result<String> {
    let Some(original) = &artifact.original else {
        return Ok(artifact.kind.to_string());
    };
    let is_page = [
        LocalArtifactOriginalKind::Web,
        LocalArtifactOriginalKind::Claude,
    ]
    .iter()
    .any(|kind| original.kind == *kind);
    if !is_page {
        return Ok(original.kind.to_string());
    }
    let boards = boards_in(store, artifact, Content::Original).await?.len();
    Ok(if boards > 1 { "canvas" } else { "page" }.to_owned())
}

async fn shown_kind(store: &LocalArtifactStore, artifact: &LocalArtifact) -> Result<String> {
    if artifact.versions.is_empty() {
        original_kind(store, artifact).await
    } else {
        Ok(artifact.kind.to_string())
    }
}

/// `text` after a word, when there is one.
fn with_word(word: &str, text: Option<&String>) -> String {
    let text = text.filter(|text| !text.is_empty());
    text.map_or_else(String::new, |text| format!("{word}{text}"))
}

pub(crate) async fn list_artifacts(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let task = task_of(params, context)?;
    let store = store_of(context)?;
    let artifacts = store.list(&task.id).await?;
    let number = task.display_id;
    if artifacts.is_empty() {
        let response = CommandResponse::told(
            format!("Task #{number} has no local artifacts. kangentic_artifact_save saves one."),
            json!({ "artifacts": [] }),
        );
        return Ok(routed(context, Routing::Usual, response));
    }
    let kinds = try_join_all(
        artifacts
            .iter()
            .map(|artifact| shown_kind(&store, artifact)),
    )
    .await?;
    let what = if artifacts.len() == 1 {
        "artifact"
    } else {
        "artifacts"
    };
    let mut lines = vec![format!(
        "Task #{number} has {} local {what}:",
        artifacts.len()
    )];
    lines.extend(artifacts.iter().zip(&kinds).map(|(artifact, kind)| {
        let original = artifact
            .original
            .as_ref()
            .map_or_else(String::new, |original| {
                let from = with_word(" from ", original.url.as_ref());
                format!(" Original: {}{from}.", original.kind)
            });
        let versions = listed_version_line(artifact);
        format!(
            "- {}: \"{}\" ({kind}), {versions}.{original}",
            artifact.id, artifact.name
        )
    }));
    let listed = artifacts.iter().zip(&kinds).map(|(artifact, kind)| {
        json!({
            "id": artifact.id,
            "name": artifact.name,
            "kind": kind,
            "latestVersion": latest_version(artifact),
            "versions": artifact.versions,
        })
    });
    let data = json!({
        "artifacts": listed.collect::<Vec<Value>>(),
        "location": store.location(),
    });
    let response = CommandResponse::told(lines.join("\n"), data);
    Ok(routed(context, Routing::Usual, response))
}

/// `decisionLetterOf`: the letter a board's options start with, or that of its place.
fn decision_letter(label: &str, board_index: usize) -> String {
    static CODE: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^([A-Z]+)\d", ""));
    let code = CODE.group(trim(label), 1);
    code.map_or_else(|| board_letter(board_index), str::to_owned)
}

/// `decisionState`: what a board asks the owner, or what they picked.
fn decision_state(board: &CanvasBoard, board_index: usize) -> String {
    let options = board.options.as_deref().unwrap_or_default();
    let Some(first) = options.first() else {
        return String::new();
    };
    let letter = decision_letter(&first.label, board_index);
    if let Some((_, picked)) = board.picked_option() {
        return format!(
            ". Board {letter}, settled: picked \"{}\"",
            trim(&picked.label)
        );
    }
    let options = options.iter().map(|option| {
        let recommended = if option.recommended.is_some() {
            " (recommended)"
        } else {
            ""
        };
        format!("\"{}\"{recommended}", trim(&option.label))
    });
    let options: Vec<String> = options.collect();
    format!(". Board {letter}, open: {}", options.join(", "))
}

fn board_lines(boards: &[CanvasBoard]) -> Vec<String> {
    let mut lines = vec![format!(
        "{CANVAS_MANIFEST_FILE} lists {} boards:",
        boards.len()
    )];
    lines.extend(boards.iter().enumerate().map(|(index, board)| {
        let CanvasBoard {
            file, title, width, ..
        } = board;
        let state = decision_state(board, index);
        format!("- {file}: \"{title}\", {width}px wide{state}")
    }));
    lines
}

pub(crate) async fn read_artifact(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let task = task_of(params, context)?;
    let store = store_of(context)?;
    let artifact = named_artifact(params, &store, &task).await?;
    let version = version_of(&artifact, params.given("version"))?;
    let folder = folder_for_agent(&store, context, &task.id, &artifact.id, version)?;
    let is_original = matches!(version, Content::Original);
    let kind = if is_original {
        original_kind(&store, &artifact).await?
    } else {
        artifact.kind.to_string()
    };
    let label = version_label(version);
    let mut lines = vec![format!(
        "\"{}\" ({kind}), {label}. Its files are in {folder}",
        artifact.name
    )];
    if let Some(original) = artifact.original.as_ref().filter(|_| is_original) {
        lines.push(format!(
            "The Original is {}{}{}.",
            original.kind,
            with_word(" from ", original.url.as_ref()),
            with_word(", file ", original.file.as_ref())
        ));
        if let Some(readable) = original.readable.as_ref().filter(|file| !file.is_empty()) {
            lines.push(format!(
                "You cannot read that file as it is. Read {readable} beside it, a readable copy of it."
            ));
        }
        let boards = boards_in(&store, &artifact, version).await?;
        if boards.len() > 1 {
            lines.extend(board_lines(&boards));
        }
    } else if artifact.kind == LocalArtifactKind::Canvas {
        let boards = boards_in(&store, &artifact, version).await?;
        if !boards.is_empty() {
            lines.extend(board_lines(&boards));
        }
    } else {
        lines.push(format!("The page is {PAGE_ENTRY_FILE}."));
        let readable = store.read_file(&task.id, &artifact.id, version, READABLE_COPY_FILE);
        if readable.await?.is_some() {
            lines.push(format!(
                "{READABLE_COPY_FILE} beside it is a readable copy of a file you cannot read as it is."
            ));
        }
    }
    if let Content::Version(number) = version {
        let version = artifact
            .versions
            .iter()
            .find(|entry| entry.number == number);
        lines.extend(version.map(read_note_lines).unwrap_or_default());
    }
    let read_routing = read_routing_line(context.caller.design_role);
    lines.push(
        read_routing
            .unwrap_or("Copy the folder somewhere of your own to change it, then save the result with kangentic_artifact_save and this artifactId. A saved version never changes.")
            .to_owned(),
    );
    let data = json!({
        "artifactId": artifact.id,
        "version": version_value(version),
        "folder": folder,
        "location": context.app.paths.location(),
    });
    let routing = if read_routing.is_some() {
        Routing::Said
    } else {
        Routing::Usual
    };
    let response = CommandResponse::told(lines.join("\n"), data);
    Ok(routed(context, routing, response))
}

#[cfg(test)]
mod tests {
    use kangentic_shared_domain::js::first_units;

    use super::*;

    #[test]
    fn a_word_that_ends_at_forty_is_no_place_to_cut() {
        let text = format!("{} {}", "a".repeat(40), "b".repeat(60));
        assert_eq!(cut_note(&text), format!("{}...", first_units(&text, 80)));
    }
}
