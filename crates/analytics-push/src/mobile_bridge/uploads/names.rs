//! What an upload and its folder are called.

use std::path::{Path, PathBuf};

use kangentic_shared_domain::js as shared_js;

use crate::js;

pub const UPLOADS_FOLDER: &str = "uploads";

/// Short enough that a project folder of about 130 characters still fits Windows' limit of 260 for a path.
const MAX_STORED_NAME_LENGTH: usize = 64;
const MAX_KEPT_EXTENSION_LENGTH: usize = 16;
const MAX_DISPLAY_NAME_LENGTH: usize = 255;

/// 2020-01-01. No upload is older, so a folder whose "time" is earlier has a word there. It lies years before
/// uploads existed, so that a computer whose clock runs behind still writes names the sweep can read.
const EARLIEST_UPLOAD_TIME_MS: f64 = 1_577_836_800_000.0;

/// An id is 16 random bytes as base64url.
const UPLOAD_ID_LENGTH: usize = 22;

/// How the app names and types the files of a task.
pub trait AttachmentNames: Send + Sync {
    /// `sanitizeAttachmentFilename`: the name with only characters that every file system takes.
    fn safe_name(&self, name: &str) -> String;

    /// `mediaTypeForFilename`: what the name's extension says the file holds.
    fn media_type(&self, name: &str) -> String;
}

fn last_part(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or_default()
}

fn is_windows_device(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    match name.as_bytes() {
        b"con" | b"prn" | b"aux" | b"nul" => true,
        [b'c', b'o', b'm', digit] | [b'l', b'p', b't', digit] => digit.is_ascii_digit(),
        _ => false,
    }
}

/// `path.extname`, for a name with no folder that is not dots alone.
fn extension(name: &str) -> &str {
    match name.rfind('.') {
        None | Some(0) => "",
        Some(dot) => &name[dot..],
    }
}

/// A name safe on every file system: short, never dots alone or the name of a Windows device, and with its
/// extension.
///
/// A file called `.pasted` keeps that name, as it does in the original, and the marker of a pasted upload is
/// then written over it.
#[must_use]
pub fn stored_upload_name(filename: &str, names: &dyn AttachmentNames) -> String {
    let mut safe = names.safe_name(last_part(filename));
    if safe.bytes().all(|byte| byte == b'.') {
        "upload".clone_into(&mut safe);
    }
    // Windows reads the name before the first dot as the device, so `nul.tar.gz` is `nul`.
    if is_windows_device(safe.split('.').next().unwrap_or_default()) {
        safe.insert(0, '_');
    }
    if shared_js::length(&safe) <= MAX_STORED_NAME_LENGTH {
        return safe;
    }
    let extension = Some(extension(&safe))
        .filter(|extension| shared_js::length(extension) <= MAX_KEPT_EXTENSION_LENGTH)
        .unwrap_or_default();
    let kept = shared_js::first_units(&safe, MAX_STORED_NAME_LENGTH - shared_js::length(extension));
    format!("{kept}{extension}")
}

/// The phone's name to show: one line, without a folder, and not too long.
pub(super) fn display_name(filename: &str) -> String {
    let one_line = last_part(filename).replace(|character: char| character.is_ascii_control(), "");
    match js::trim(&one_line) {
        "" => "upload".to_owned(),
        name => js::first_units(name, MAX_DISPLAY_NAME_LENGTH),
    }
}

/// `<begin time in base 36>-<upload id>`
#[must_use]
pub fn upload_folder_name(begun_at_ms: i64, upload_id: &str) -> String {
    let mut digits = Vec::new();
    let mut left = begun_at_ms.unsigned_abs();
    loop {
        let digit = u32::try_from(left % 36).unwrap_or_default();
        digits.push(char::from_digit(digit, 36).unwrap_or('0'));
        left /= 36;
        if left == 0 {
            break;
        }
    }
    if begun_at_ms < 0 {
        digits.push('-');
    }
    let time: String = digits.into_iter().rev().collect();
    format!("{time}-{upload_id}")
}

/// What the name of an upload's folder says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadFolder {
    pub begun_at_ms: i64,
    pub upload_id: String,
}

/// `None` for a name the store did not write.
#[must_use]
pub fn parse_upload_folder_name(name: &str) -> Option<UploadFolder> {
    let (time, upload_id) = name.split_once('-')?;
    let is_id = upload_id.len() == UPLOAD_ID_LENGTH
        && upload_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'));
    let is_time = !time.is_empty()
        && time
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte.is_ascii_lowercase());
    if !is_id || !is_time {
        return None;
    }
    let digits = time.chars().filter_map(|digit| digit.to_digit(36));
    let begun_at = digits.fold(0.0, |whole, digit| whole * 36.0 + f64::from(digit));
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a time past what fits is in the far future either way"
    )]
    let begun_at_ms = begun_at as i64;
    (begun_at.is_finite() && begun_at >= EARLIEST_UPLOAD_TIME_MS).then(|| UploadFolder {
        begun_at_ms,
        upload_id: upload_id.to_owned(),
    })
}

#[must_use]
pub fn uploads_root(project_path: &Path) -> PathBuf {
    project_path.join(".kangentic").join(UPLOADS_FOLDER)
}
