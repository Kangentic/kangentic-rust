//! What a person brings to start an artifact from, and the files among it.

use std::sync::Arc;

use base64::alphabet;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig};
use base64::engine::{DecodePaddingMode, Engine};
use kangentic_agent_common::files::EntryKind;
use kangentic_browser_sessions::lanes::DEFAULT_LANE_WIDTH;
use kangentic_remote_hosts::disk::Disk;
use kangentic_shared_content::artifacts::canvas_manifest::{
    CanvasBoard, CanvasManifest, MAX_BOARD_TITLE_LENGTH, PAGE_ENTRY_FILE,
};
use kangentic_shared_content::artifacts::local_artifacts::{
    MAX_ARTIFACT_FILE_BYTES, UNNAMED_ORIGINAL, clean_artifact_name,
};
use kangentic_shared_types::{LocalArtifactOriginalKind, Number, ValueLocation};

use super::conversions::FileConversions;
use super::file::ConvertedFile;
use crate::blocking;
use crate::canvas_manifest_file::{allowed_board_width, canvas_manifest_file};
use crate::error::{Result, failed, refused};
use crate::files::{ArtifactCopySource, CopyProgress, CopyStop};
use crate::js::cut;
use crate::source_files::LocalFile;
use crate::store::ArtifactFileInput;

/// An original that is ready to be saved.
#[derive(Clone)]
pub struct OriginalInput {
    pub name: String,
    pub kind: LocalArtifactOriginalKind,
    pub url: Option<String>,
    pub files: Vec<ArtifactFileInput>,
    pub readable: Option<String>,
    /// Taken from an agent's own browser.
    pub captured: bool,
    /// Maybe a weak copy: the next good one takes its place.
    pub provisional: bool,
}

impl OriginalInput {
    #[must_use]
    pub const fn new(
        name: String,
        kind: LocalArtifactOriginalKind,
        files: Vec<ArtifactFileInput>,
    ) -> Self {
        Self {
            name,
            kind,
            url: None,
            files,
            readable: None,
            captured: false,
            provisional: false,
        }
    }

    fn converted(name: String, converted: ConvertedFile) -> Self {
        Self {
            readable: converted.readable,
            ..Self::new(name, converted.kind, converted.files)
        }
    }
}

/// `linkBoardManifest(title, pageWidth)`: a saved page as a canvas of one board. Without a width it is as wide as
/// the page it was opened in. A title that is cut inside a character ends in U+FFFD, where the original writes
/// the escape of its half.
///
/// # Errors
/// Never: a manifest always has a JSON form.
pub fn link_board_manifest(title: &str, page_width: Option<f64>) -> Result<ArtifactFileInput> {
    canvas_manifest_file(&CanvasManifest {
        boards: vec![CanvasBoard {
            file: PAGE_ENTRY_FILE.to_owned(),
            title: cut(title, MAX_BOARD_TITLE_LENGTH).into_owned(),
            width: Number::new(allowed_board_width(
                page_width.unwrap_or(DEFAULT_LANE_WIDTH),
            )),
            options: None,
            fidelity: None,
        }],
    })
}

/// How a large file is watched while it is copied.
#[derive(Clone, Default)]
pub struct FileTransfer {
    pub stop: Option<CopyStop>,
    pub on_progress: Option<CopyProgress>,
}

const UNREADABLE: &str = "That file could not be read.";
const EMPTY: &str = "That file is empty.";

fn name_of_file(conversions: &FileConversions, file_name: &str) -> String {
    let platform = conversions.platform;
    let name = platform.basename_without(file_name, platform.extname(file_name));
    clean_artifact_name(name).unwrap_or_else(|| UNNAMED_ORIGINAL.to_owned())
}

/// `originalFromPath(fileName, sourcePath, transfer)`: a file of this computer, read only when its page needs
/// that.
///
/// # Errors
/// When it is no file, is empty, or cannot be read.
pub async fn original_from_path(
    conversions: &FileConversions,
    disk: &Arc<dyn Disk>,
    file_name: Option<&str>,
    source_path: Option<&str>,
    transfer: FileTransfer,
) -> Result<OriginalInput> {
    let Some(path) = source_path.filter(|path| conversions.platform.is_absolute(path)) else {
        return refused(UNREADABLE);
    };
    let (asked, asked_path) = (disk.clone(), path.to_owned());
    let stat = blocking(move || {
        asked
            .stat(&asked_path)
            .map_err(|error| failed(&error.to_string()))
    })
    .await;
    let Ok(stat) = stat else {
        return refused(UNREADABLE);
    };
    if stat.kind != EntryKind::File {
        return refused("That is not a file.");
    }
    if stat.size == 0 {
        return refused(EMPTY);
    }
    let shown_name = file_name
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| conversions.platform.basename(path));
    let file = LocalFile {
        disk: disk.clone(),
        name: shown_name.to_owned(),
        source: ArtifactCopySource {
            stop: transfer.stop,
            on_progress: transfer.on_progress,
            ..ArtifactCopySource::new(ValueLocation::Local, path.to_owned(), stat.size)
        },
    };
    let converted = conversions.convert_at(&file).await?;
    Ok(OriginalInput::converted(
        name_of_file(conversions, shown_name),
        converted,
    ))
}

/// `Buffer.from(text, 'base64')`: takes both alphabets, passes over any other character, and ends at the first
/// `=`.
pub(crate) fn from_base64(text: &str) -> Vec<u8> {
    const LENIENT: GeneralPurpose = GeneralPurpose::new(
        &alphabet::STANDARD,
        GeneralPurposeConfig::new()
            .with_decode_allow_trailing_bits(true)
            .with_decode_padding_mode(DecodePaddingMode::RequireNone),
    );
    let characters = text.bytes().take_while(|byte| *byte != b'=');
    let mut characters: Vec<u8> = characters
        .filter_map(|byte| match byte {
            b'-' => Some(b'+'),
            b'_' => Some(b'/'),
            b'+' | b'/' => Some(byte),
            _ => byte.is_ascii_alphanumeric().then_some(byte),
        })
        .collect();
    if characters.len() % 4 == 1 {
        // Six bits, which make no byte.
        characters.pop();
    }
    // Only characters of the alphabet are left, in a length that decodes.
    LENIENT.decode(characters).unwrap_or_default()
}

/// `originalFromFile(fileName, dataBase64)`: a file that came as its bytes.
///
/// # Errors
/// When there are no bytes, or more than an artifact's file may have.
pub async fn original_from_file(
    conversions: &FileConversions,
    file_name: Option<&str>,
    data_base64: Option<&str>,
) -> Result<OriginalInput> {
    let (Some(file_name), Some(data)) = (file_name, data_base64) else {
        return refused(UNREADABLE);
    };
    let bytes = from_base64(data);
    if bytes.is_empty() {
        return refused(EMPTY);
    }
    if bytes.len() as u64 > MAX_ARTIFACT_FILE_BYTES {
        return refused("That file is larger than 25 MB.");
    }
    let name = name_of_file(conversions, file_name);
    let converted = conversions.convert(file_name, bytes).await?;
    Ok(OriginalInput::converted(name, converted))
}
