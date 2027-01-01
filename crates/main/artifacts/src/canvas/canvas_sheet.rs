//! The stylesheet that frames a canvas, which the app keeps in every drawing folder.

use std::collections::HashSet;
use std::sync::LazyLock;

use kangentic_agent_common::Platform;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_shared_content::artifacts::canvas_manifest::is_safe_relative_file;
use kangentic_shared_domain::js::trim;
use kangentic_shared_types::Task;

use crate::error::Result;
use crate::files::ArtifactFs;
use crate::service::{ArtifactPlace, LocalArtifacts, TaskDrawings};
use crate::store::ArtifactFileInput;

pub const CANVAS_SHEET_FILE: &str = "kangentic-canvas.css";
/// The sheet, with what a design agent has to know to use it in its first comment.
pub const CANVAS_SHEET: &str = include_str!("../styles/kangentic-canvas.css");

/// A larger file is not the sheet.
const MAX_COMPARED_BYTES: u64 = 256 * 1024;

/// Puts the sheet in a drawing folder, unless it is there already. The answer is its path.
///
/// # Errors
/// When it cannot be written.
pub async fn write_canvas_sheet(drawings: &dyn ArtifactFs, folder: &str) -> Result<String> {
    let path = drawings.join(&[folder, CANVAS_SHEET_FILE]);
    let present = drawings.read_file(&path, MAX_COMPARED_BYTES).await;
    // One that cannot be read is replaced.
    if present.ok().flatten().as_deref() != Some(CANVAS_SHEET.as_bytes()) {
        drawings.write_file(&path, CANVAS_SHEET.as_bytes()).await?;
    }
    Ok(path)
}

impl LocalArtifacts {
    /// `writeTaskCanvasSheet(place, task)`: the task's drawing folder, with the sheet in it.
    ///
    /// # Errors
    /// When the project's host is not available, or the sheet cannot be written.
    pub async fn write_task_canvas_sheet(
        &self,
        place: &ArtifactPlace,
        task: &Task,
    ) -> Result<TaskDrawings> {
        let drawings = self.task_drawings(place, task)?;
        write_canvas_sheet(drawings.drawings.as_ref(), &drawings.folder).await?;
        Ok(drawings)
    }
}

static SHEET_LINK: LazyLock<JsRegex> =
    LazyLock::new(|| JsRegex::new(r#"\bhref\s*=\s*["']([^"'?#]*)(?:[?#][^"']*)?["']"#, "i"));

/// The files of a save, with the sheet beside every page that links it and brings none of its own.
#[must_use]
pub fn with_canvas_sheet(mut files: Vec<ArtifactFileInput>) -> Vec<ArtifactFileInput> {
    let mut held: HashSet<String> = files.iter().map(|file| file.path.to_lowercase()).collect();
    let mut added = Vec::new();
    for file in &files {
        let path = file.path.to_lowercase();
        let Some(bytes) = file
            .as_bytes()
            .filter(|_| path.ends_with(".html") || path.ends_with(".htm"))
        else {
            continue;
        };
        let page = String::from_utf8_lossy(bytes);
        for link in SHEET_LINK.captures_iter(&page) {
            let address = trim(link.get(1).map_or("", |address| address.as_str()));
            if Platform::Linux.basename(address) != CANVAS_SHEET_FILE
                || address.contains(':')
                || address.starts_with('/')
            {
                continue;
            }
            let folder = Platform::Linux.dirname(&file.path);
            let sheet = Platform::Linux.join(&[&folder, address]);
            if is_safe_relative_file(&sheet) && held.insert(sheet.to_lowercase()) {
                added.push(ArtifactFileInput::bytes(sheet, CANVAS_SHEET));
            }
        }
    }
    files.extend(added);
    files
}
