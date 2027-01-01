//! `handleArtifactPicture`: a picture of a board, saved or not, for the agent to look at.

use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use futures_util::future::LocalBoxFuture;
use kangentic_app_traits::PartError;
use kangentic_artifacts::actions::{ArtifactScope, OneOffFiles};
use kangentic_artifacts::artifacts::design_roles::routes_designs;
use kangentic_artifacts::canvas::canvas_manifest_file::listed_boards;
use kangentic_artifacts::canvas::canvas_sheet::with_canvas_sheet;
use kangentic_artifacts::canvas::motion_steps::{MotionStep, motion_steps_of};
use kangentic_artifacts::design_kit::without_unused_kit;
use kangentic_artifacts::pictures::picture_size::PictureCrop;
use kangentic_artifacts::pictures::talk::PictureTarget;
use kangentic_artifacts::pictures::{
    DrawError, DrawnPicture, LabeledFrame, PicturePurpose, ShownPicture, ShownPictureType,
    capture_cause,
};
use kangentic_artifacts::store::{
    ArtifactFileInput, Content, FileContent, LocalArtifactStore, check_version_files,
};
use kangentic_remote_hosts::disk::Disk;
use kangentic_remote_hosts::files::host_transfer::{HostAccess, HostFileRead, read_host_bytes};
use kangentic_shared_content::artifacts::canvas_manifest::{
    CANVAS_MANIFEST_FILE, CanvasBoard, CanvasManifest, MAX_BOARD_TITLE_LENGTH, MAX_BOARD_WIDTH,
    MIN_BOARD_WIDTH, PAGE_ENTRY_FILE, is_safe_relative_file,
};
use kangentic_shared_content::artifacts::local_artifacts::MAX_ARTIFACT_VERSION_BYTES;
use kangentic_shared_domain::js::{compare_units, trim};
use kangentic_shared_types::{LocalArtifact, LocalArtifactKind, Number, ValueLocation};
use serde_json::{Map, Value, json};

use super::changes::shown_version;
use super::read::boards_in;
use super::{
    Routing, files_at_agent_path, named_artifact, place_of, routed, store_of, task_of,
    version_label, version_of,
};
use crate::app::{PictureFolder, Shot};
use crate::context::CommandContext;
use crate::error::{CommandError, Result, decline};
use crate::js::cut;
use crate::params::Params;
use crate::response::{CommandResponse, Picture, PictureType};

const LONE_BOARD_WIDTH: f64 = 1280.0;
const MAX_NAMED_FRAMES: usize = 5;

/// `pictureTargetOf`: the part of the board to draw. `None` for the whole.
fn target_of(params: Params<'_>) -> Result<Option<PictureTarget>> {
    let selector = params
        .text("selector")
        .map(trim)
        .filter(|selector| !selector.is_empty());
    let crop = match (selector, params.value("crop")) {
        (Some(_), Some(_)) => return decline("Pass selector or crop, not both."),
        (Some(selector), None) => return Ok(Some(PictureTarget::Selector(selector.to_owned()))),
        (None, None) => return Ok(None),
        (None, Some(crop)) => crop,
    };
    let side = |name: &str| crop.get(name).and_then(Value::as_f64);
    let sides = (side("x"), side("y"), side("width"), side("height"));
    let (Some(x), Some(y), Some(width), Some(height)) = sides else {
        return decline("crop needs x, y, width and height, in the board's own pixels.");
    };
    if x < 0.0 || y < 0.0 || width <= 0.0 || height <= 0.0 {
        return decline(
            "crop must sit on the board: x and y at 0 or more, width and height above 0.",
        );
    }
    Ok(Some(PictureTarget::Crop(PictureCrop {
        x,
        y,
        width,
        height,
    })))
}

/// `BoardPick`: which board to draw.
#[derive(Debug, Clone, Copy)]
enum BoardPick<'a> {
    /// By its place on the canvas, from 0.
    Place(Number),
    File {
        file: &'a str,
        width: Option<Number>,
    },
}

fn is_html(file: &str) -> bool {
    let file = file.to_ascii_lowercase();
    file.ends_with(".html") || file.ends_with(".htm")
}

fn whole_number(value: &Value) -> Option<f64> {
    value.as_f64().filter(|number| number.fract() == 0.0)
}

/// `boardPickOf`
fn pick_of(params: Params<'_>) -> Result<BoardPick<'_>> {
    let file = params
        .text("file")
        .map(trim)
        .filter(|file| !file.is_empty());
    let (board, width) = (params.value("board"), params.value("width"));
    let Some(file) = file else {
        if width.is_some() {
            return decline(
                "width goes with file. A canvas board is drawn at the width its canvas.json gives it.",
            );
        }
        let place = board.map_or(Some(0.0), whole_number);
        return match place.filter(|place| *place >= 0.0) {
            Some(place) => Ok(BoardPick::Place(Number::new(place))),
            None => decline(
                "board is a board's place on the canvas, counted from 0. Omit it for the first.",
            ),
        };
    };
    if board.is_some() {
        return decline("Pass board or file, not both.");
    }
    if !is_safe_relative_file(file) || !is_html(file) {
        return decline(
            "file is an .html file by its path inside the folder, like \"frames/header.html\".",
        );
    }
    let widths = f64::from(MIN_BOARD_WIDTH)..=f64::from(MAX_BOARD_WIDTH);
    let checked = width.map(|width| whole_number(width).filter(|width| widths.contains(width)));
    match checked {
        Some(None) => decline(format!(
            "width is a whole number of pixels from {MIN_BOARD_WIDTH} to {MAX_BOARD_WIDTH}."
        )),
        width => Ok(BoardPick::File {
            file,
            width: width.flatten().map(Number::new),
        }),
    }
}

/// `loneBoardManifest`: a `canvas.json` of one file, which has the title and width of the board it is.
fn lone_board_manifest(
    file: &str,
    width: Option<Number>,
    listed: &[CanvasBoard],
) -> Result<Vec<u8>> {
    let known = listed.iter().find(|board| board.file == file);
    let title = known.map_or(file, |board| &board.title);
    let width = width.or(known.map(|board| board.width));
    let manifest = CanvasManifest {
        boards: vec![CanvasBoard {
            file: file.to_owned(),
            title: cut(title, MAX_BOARD_TITLE_LENGTH),
            width: width.unwrap_or(Number::new(LONE_BOARD_WIDTH)),
            options: None,
            fidelity: None,
        }],
    };
    serde_json::to_vec(&manifest).map_err(|error| crate::CommandError::App(Box::new(error)))
}

/// The files of a draft, as the board loads them.
struct DraftFiles {
    by_path: HashMap<String, ArtifactFileInput>,
    /// Takes the place of the folder's own `canvas.json`.
    manifest: Option<Vec<u8>>,
    disk: Arc<dyn Disk>,
    access: Option<Arc<dyn HostAccess>>,
}

#[async_trait]
impl OneOffFiles for DraftFiles {
    /// `draftFileBytes`. A file that went away, or is larger than a version, is not there.
    async fn read(&self, file: &str) -> Result<Option<Vec<u8>>, PartError> {
        if let Some(manifest) = self
            .manifest
            .as_ref()
            .filter(|_| file == CANVAS_MANIFEST_FILE)
        {
            return Ok(Some(manifest.clone()));
        }
        let source = match self.by_path.get(file).map(|held| &held.content) {
            None => return Ok(None),
            Some(FileContent::Bytes(bytes)) => return Ok(Some(bytes.clone())),
            Some(FileContent::CopyFrom(source)) => source,
        };
        if source.size > MAX_ARTIFACT_VERSION_BYTES {
            return Ok(None);
        }
        if source.place == ValueLocation::Local {
            let (disk, path) = (self.disk.clone(), source.path.clone());
            let read = tokio::task::spawn_blocking(move || disk.read(&path)).await;
            return Ok(read.ok().and_then(Result::ok));
        }
        let Some(access) = &self.access else {
            return Ok(None);
        };
        let read = read_host_bytes(&**access, &source.path, MAX_ARTIFACT_VERSION_BYTES, None).await;
        match read {
            Ok(HostFileRead::Bytes(bytes)) => Ok(Some(bytes)),
            Ok(_) => Ok(None),
            Err(error) => Err(host_failure(&error)),
        }
    }
}

/// A read of the host that failed. The viewer answers it as a file that failed to load.
fn host_failure(error: &kangentic_remote_hosts::error::HostError) -> PartError {
    PartError::Refused(error.message().to_owned())
}

/// The files of a saved version with a `canvas.json` of its own.
struct SavedFiles {
    store: LocalArtifactStore,
    task_id: String,
    artifact_id: String,
    version: Content,
    manifest: Vec<u8>,
}

#[async_trait]
impl OneOffFiles for SavedFiles {
    async fn read(&self, file: &str) -> Result<Option<Vec<u8>>, PartError> {
        if file == CANVAS_MANIFEST_FILE {
            return Ok(Some(self.manifest.clone()));
        }
        let Self {
            store,
            task_id,
            artifact_id,
            version,
            ..
        } = self;
        store.read_file(task_id, artifact_id, *version, file).await
    }
}

/// How the pictures are asked for.
struct Ask<'a> {
    target: Option<PictureTarget>,
    steps: Option<Vec<MotionStep>>,
    folder: &'a dyn PictureFolder,
}

impl Ask<'_> {
    fn shot(&self, board: u32) -> Shot<'_> {
        Shot {
            board,
            target: self.target.as_ref(),
            steps: self.steps.as_deref(),
        }
    }

    /// What the picture shows, in words.
    fn part(&self) -> String {
        match &self.target {
            None => "the whole board".to_owned(),
            Some(PictureTarget::Selector(selector)) => format!("the element {selector} finds"),
            Some(PictureTarget::Crop(_)) => "the crop you named".to_owned(),
        }
    }
}

/// `PictureSubject`
struct Subject<'a> {
    label: &'a str,
    /// Which board, with a space before it and a comma after it.
    place: &'a str,
    selector_hint: &'static str,
    note: &'static str,
}

type Drawing<'a> = LocalBoxFuture<'a, Result<Option<DrawnPicture>, DrawError>>;

fn answer_picture(shown: Option<ShownPicture>) -> Option<Picture> {
    shown.map(|shown| Picture {
        base64: shown.base64,
        mime_type: match shown.mime_type {
            ShownPictureType::Png => PictureType::Png,
            ShownPictureType::Jpeg => PictureType::Jpeg,
        },
    })
}

/// `failedFramesNote`
fn failed_frames_note(failed_frames: &[String]) -> String {
    let count = failed_frames.len();
    if count == 0 {
        return String::new();
    }
    let named = failed_frames[..count.min(MAX_NAMED_FRAMES)].join(", ");
    let more = if count > MAX_NAMED_FRAMES {
        format!(" and {} more", count - MAX_NAMED_FRAMES)
    } else {
        String::new()
    };
    let frames = if count == 1 { "frame" } else { "frames" };
    format!(
        " {count} {frames} on this board did not load: {named}{more}. A board cannot frame another file or a site: put the frame's markup in the board itself."
    )
}

/// `pictured`: draws a board, saves the picture for the agent and shows it one that fits in the answer.
async fn pictured(
    context: &CommandContext,
    subject: Subject<'_>,
    ask: &Ask<'_>,
    drawing: Drawing<'_>,
) -> Result<CommandResponse> {
    let Subject {
        label,
        place,
        selector_hint,
        note,
    } = subject;
    let drawn = match drawing.await {
        Ok(drawn) => drawn,
        Err(DrawError::Step(miss)) => return decline(format!("{miss} {selector_hint}")),
        Err(DrawError::Selector(miss)) => return decline(format!("{miss} {selector_hint}")),
        Err(DrawError::Capture(cause)) => {
            // The agent gets a sentence it can act on, so the failure is reported here or nowhere.
            let word = capture_cause(&cause);
            let error = CommandError::App(Box::new(DrawError::Capture(cause)));
            context.app.reports.report_picture(&error, word);
            return decline(
                "The picture could not be drawn this time. Call kangentic_artifact_picture again for this board.",
            );
        }
        Err(DrawError::Other(error)) => return Err(error.into()),
    };
    let Some(drawn) = drawn else {
        return decline(format!(
            "{label} has no picture: it is a PDF, audio or a plain file, its page did not draw, or the crop is off the board."
        ));
    };
    let DrawnPicture {
        image,
        failed_frames,
        frames,
    } = drawn;
    let note = format!("{note}{}", failed_frames_note(&failed_frames));
    let pictures = &context.app.artifacts.pictures;
    let over_link = context.app.paths.host_id.is_some();
    let shows = !routes_designs(context.caller.design_role);
    let part = ask.part();
    let mut data = Map::new();
    let (message, shown) = if let Some(frames) = frames {
        let (listed, saved) = save_frames(context, ask, &frames).await?;
        let shown = if shows {
            pictures.shown_strip(&frames, over_link).await?
        } else {
            None
        };
        let look = if shown.is_some() {
            "They are shown below side by side, in step order."
        } else {
            "Read each with your own Read tool."
        };
        let count = saved.len();
        let what = if count == 1 { "picture" } else { "pictures" };
        data.insert("frames".to_owned(), Value::Array(saved));
        let late = if frames.iter().any(|frame| frame.late_ms > 0) {
            " Chromium failed the first try at a picture marked late, so it and every picture after it show a later moment than the steps say. Run the check again if the timing matters."
        } else {
            ""
        };
        let message = format!(
            "Ran the steps on {label},{place} and saved {count} {what} of {part}: {listed}.{late} {look} {note}"
        );
        (message, shown)
    } else {
        let png = pictures.png(&image, PicturePurpose::Agent).await?;
        let delivered = ask.folder.save(png.clone()).await?;
        let shown = if shows {
            pictures.shown(&image, &png, over_link).await?
        } else {
            None
        };
        let look = match &shown {
            None => "Read it with your own Read tool, or copy it where you need it.".to_owned(),
            Some(shown) if shown.width == image.width => "It is shown below.".to_owned(),
            Some(shown) => format!(
                "It is shown below at {}x{}. Pass selector or crop to see a part of it at full size.",
                shown.width, shown.height
            ),
        };
        let (width, height) = (image.width, image.height);
        let file_path = &delivered.file_path;
        let message = format!(
            "Saved a picture of {label},{place} {part}, to {file_path} ({width}x{height} pixels). {look} {note}"
        );
        data.insert("filePath".to_owned(), json!(delivered.file_path));
        data.insert("location".to_owned(), json!(delivered.location));
        if let Some(path) = delivered.local_file_path.filter(|path| !path.is_empty()) {
            data.insert("localFilePath".to_owned(), json!(path));
        }
        data.insert("width".to_owned(), json!(width));
        data.insert("height".to_owned(), json!(height));
        data.insert("bytes".to_owned(), json!(delivered.bytes));
        (message, shown)
    };
    if !failed_frames.is_empty() {
        data.insert("failedFrames".to_owned(), json!(failed_frames));
    }
    let response = CommandResponse {
        picture: answer_picture(shown),
        ..CommandResponse::told(message, Value::Object(data))
    };
    Ok(routed(context, Routing::Usual, response))
}

/// Saves each picture of a motion check. A list of them in words, and as data.
async fn save_frames(
    context: &CommandContext,
    ask: &Ask<'_>,
    frames: &[LabeledFrame],
) -> Result<(String, Vec<Value>)> {
    let (mut listed, mut saved) = (Vec::new(), Vec::new());
    for frame in frames {
        let LabeledFrame {
            label,
            image,
            late_ms,
        } = frame;
        let pictures = &context.app.artifacts.pictures;
        let png = pictures.png(image, PicturePurpose::MotionStep).await?;
        let delivered = ask.folder.save(png).await?;
        let (width, height) = (image.width, image.height);
        let late = if *late_ms > 0 {
            format!(", taken {late_ms} ms late")
        } else {
            String::new()
        };
        listed.push(format!(
            "\"{label}\" {} ({width}x{height}{late})",
            delivered.file_path
        ));
        let mut frame = Map::new();
        frame.insert("label".to_owned(), json!(label));
        frame.insert("filePath".to_owned(), json!(delivered.file_path));
        frame.insert("location".to_owned(), json!(delivered.location));
        if let Some(path) = delivered.local_file_path.filter(|path| !path.is_empty()) {
            frame.insert("localFilePath".to_owned(), json!(path));
        }
        frame.insert("width".to_owned(), json!(width));
        frame.insert("height".to_owned(), json!(height));
        if *late_ms > 0 {
            frame.insert("lateMs".to_owned(), json!(late_ms));
        }
        saved.push(Value::Object(frame));
    }
    Ok((listed.join("; "), saved))
}

fn board_count_line(count: usize) -> String {
    let boards = if count == 1 { "board" } else { "boards" };
    format!("{count} {boards}, counted from 0")
}

/// `whereOf`
fn board_place(board: u32, title: &str) -> String {
    if title.is_empty() {
        String::new()
    } else {
        format!(" board {board} \"{title}\",")
    }
}

/// The board's place, when the canvas has that many.
fn place_among(place: Number, count: usize) -> Option<u32> {
    let place = u32::try_from(place.as_i64()?).ok()?;
    (usize::try_from(place).ok()? < count).then_some(place)
}

/// The title of a board. One that no canvas lists has none.
fn title_at(boards: &[CanvasBoard], place: u32) -> &str {
    let board = usize::try_from(place)
        .ok()
        .and_then(|place| boards.get(place));
    board.map_or("", |board| &board.title)
}

/// `draftPictureOf`: a board of files that are not saved.
async fn draft_picture(
    context: &CommandContext,
    source_path: &str,
    pick: BoardPick<'_>,
    ask: &Ask<'_>,
) -> Result<CommandResponse> {
    let files = files_at_agent_path(context, source_path).await?;
    let files = without_unused_kit(with_canvas_sheet(files));
    let find = |path: &str| files.iter().rfind(|file| file.path == path);
    let manifest_file = find(CANVAS_MANIFEST_FILE);
    let listed = listed_boards(manifest_file.and_then(ArtifactFileInput::as_bytes));
    let mut html_files: Vec<&str> = files.iter().map(|file| file.path.as_str()).collect();
    html_files.retain(|file| is_html(file));
    html_files.sort_by(|left, right| compare_units(left, right));
    let html_files = |none: &str| {
        if html_files.is_empty() {
            none.to_owned()
        } else {
            html_files.join(", ")
        }
    };
    let (board, place, manifest) = match pick {
        BoardPick::File { file, width } => {
            if find(file).is_none() {
                return decline(format!(
                    "{source_path} holds no {file}. Its HTML files: {}.",
                    html_files("none")
                ));
            }
            let manifest = lone_board_manifest(file, width, &listed)?;
            (0, format!(" {file},"), Some(manifest))
        }
        BoardPick::Place(place) => {
            if manifest_file.is_none() && find(PAGE_ENTRY_FILE).is_none() {
                return decline(format!(
                    "{source_path} has no {CANVAS_MANIFEST_FILE} and no {PAGE_ENTRY_FILE}. Pass file to picture one of its HTML files: {}.",
                    html_files("it holds none")
                ));
            }
            let boards = match check_version_files(&files)? {
                LocalArtifactKind::Canvas => listed.as_slice(),
                LocalArtifactKind::Page => &[],
            };
            let count = if boards.is_empty() { 1 } else { boards.len() };
            let Some(board) = place_among(place, count) else {
                return decline(format!("{source_path} has {}.", board_count_line(count)));
            };
            (board, board_place(board, title_at(boards, board)), None)
        }
    };
    let draft = DraftFiles {
        by_path: files
            .into_iter()
            .map(|file| (file.path.clone(), file))
            .collect(),
        manifest,
        disk: context.app.artifacts.disk.clone(),
        access: place_of(context).host_access(),
    };
    let subject = Subject {
        label: source_path,
        place: &place,
        selector_hint: "Read the board's HTML file for a selector.",
        note: "Nothing was saved: this is a picture of your own files.",
    };
    let pictures = &context.app.artifacts.pictures;
    let drawing = pictures.draft(Arc::new(draft), ask.shot(board));
    pictured(context, subject, ask, drawing).await
}

/// `boardsOf`: the boards that can be drawn. Empty for a page, which is one board without a title.
async fn boards_of(
    store: &LocalArtifactStore,
    artifact: &LocalArtifact,
    version: Content,
) -> Result<Vec<CanvasBoard>> {
    let is_original = matches!(version, Content::Original);
    if !is_original && artifact.kind != LocalArtifactKind::Canvas {
        return Ok(Vec::new());
    }
    let mut boards = boards_in(store, artifact, version).await?;
    if is_original && boards.len() == 1 {
        boards.clear();
    }
    Ok(boards)
}

pub(crate) async fn take_picture(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let Some(folder) = context.caller.picture_folder.as_deref() else {
        return decline(
            "This connection cannot save pictures. Call kangentic_artifact_picture from an agent Kangentic started.",
        );
    };
    let target = target_of(params)?;
    let pick = pick_of(params)?;
    let steps = match motion_steps_of(params.given("steps")) {
        Ok(steps) => steps,
        Err(refusal) => return decline(refusal),
    };
    let ask = Ask {
        target,
        steps,
        folder,
    };
    let source_path = params.text("path").map(trim).unwrap_or_default();
    let names_artifact = params
        .value("artifactId")
        .is_some_and(|id| id.as_str() != Some(""));
    if !source_path.is_empty() {
        if names_artifact {
            return decline(
                "Pass artifactId for a saved version, or path for files you have not saved, not both.",
            );
        }
        if params.value("version").is_some() {
            return decline("version goes with artifactId. A path has no versions.");
        }
        return draft_picture(context, source_path, pick, &ask).await;
    }
    if !names_artifact {
        return decline(
            "Pass artifactId for a saved version (kangentic_artifact_list names each artifact's id), or path for a file or folder you have not saved.",
        );
    }
    let task = task_of(params, context)?;
    let store = store_of(context)?;
    let artifact = named_artifact(params, &store, &task).await?;
    let version = version_of(&artifact, params.given("version"))?;
    let (name, version_name) = (&artifact.name, version_label(version));
    let label = format!("\"{name}\" {version_name}");
    let subject = |place| Subject {
        label: &label,
        place,
        selector_hint: "kangentic_artifact_read names the version's files, so you can read the board's HTML for a selector.",
        note: "The owner's clipboard was not touched.",
    };
    let pictures = &context.app.artifacts.pictures;
    match pick {
        BoardPick::File { file, width } => {
            let held = store.read_file(&task.id, &artifact.id, version, file);
            if held.await?.is_none() {
                return decline(format!(
                    "{version_name} of \"{name}\" holds no {file}. kangentic_artifact_read names its files."
                ));
            }
            let listed = boards_in(&store, &artifact, version).await?;
            let files = SavedFiles {
                manifest: lone_board_manifest(file, width, &listed)?,
                store,
                task_id: task.id.clone(),
                artifact_id: artifact.id.clone(),
                version,
            };
            let drawing = pictures.draft(Arc::new(files), ask.shot(0));
            pictured(context, subject(&format!(" {file},")), &ask, drawing).await
        }
        BoardPick::Place(place) => {
            let boards = boards_of(&store, &artifact, version).await?;
            let count = boards.len().max(1);
            let Some(board) = place_among(place, count) else {
                return decline(format!(
                    "{version_name} of \"{name}\" has {}.",
                    board_count_line(count)
                ));
            };
            let place = board_place(board, title_at(&boards, board));
            let scope = ArtifactScope {
                project_id: context.project_id.clone(),
                task_id: task.id.clone(),
                place: place_of(context),
            };
            let version = shown_version(version);
            let drawing = pictures.saved(&scope, &artifact, &version, ask.shot(board));
            pictured(context, subject(&place), &ask, drawing).await
        }
    }
}

#[cfg(test)]
mod host_failure_tests {
    use kangentic_remote_hosts::error::HostError;

    use super::*;

    /// The viewer answers a refusal as a file that failed to load, and reports nothing.
    #[test]
    fn a_read_of_the_host_that_failed_is_a_refusal_with_the_hosts_words() {
        let failed = host_failure(&HostError::new("The host went away."));
        assert!(
            matches!(&failed, PartError::Refused(message) if message == "The host went away."),
            "{failed:?}"
        );
    }
}
