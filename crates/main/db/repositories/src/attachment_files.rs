//! Files that become attachments (`attachment-utils.ts`), and the name each one gets on disk.

use std::io;

use base64::Engine;
use base64::alphabet;
use base64::engine::DecodePaddingMode;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig, STANDARD};
use kangentic_shared_types::Number;
use serde::Serialize;

use crate::error::{Result, refused};
use crate::paths::{base_name, name_on_any_system};
use kangentic_shared_domain::js::round;

/// The disk attachments are kept on.
pub trait AttachmentFiles {
    /// Makes a folder and those above it.
    ///
    /// # Errors
    /// When the disk refuses.
    fn create_folder(&self, path: &str) -> io::Result<()>;
    /// # Errors
    /// When the disk refuses.
    fn write(&self, path: &str, bytes: &[u8]) -> io::Result<()>;
    /// # Errors
    /// When there is no such file, or it cannot be read.
    fn read(&self, path: &str) -> io::Result<Vec<u8>>;
    /// How large the file is. An answer of any kind says something is there.
    ///
    /// # Errors
    /// When nothing is there, or it cannot be looked at.
    fn size(&self, path: &str) -> io::Result<u64>;
    /// # Errors
    /// When the disk refuses.
    fn remove_file(&self, path: &str) -> io::Result<()>;
    /// Removes a folder that is empty.
    ///
    /// # Errors
    /// When it is not empty, or the disk refuses.
    fn remove_folder(&self, path: &str) -> io::Result<()>;
    /// Whether the disk's paths are Windows ones.
    fn windows_paths(&self) -> bool;
}

/// This computer's disk.
#[derive(Debug, Clone, Copy, Default)]
pub struct LocalAttachmentFiles;

impl AttachmentFiles for LocalAttachmentFiles {
    fn create_folder(&self, path: &str) -> io::Result<()> {
        std::fs::create_dir_all(path)
    }

    fn write(&self, path: &str, bytes: &[u8]) -> io::Result<()> {
        std::fs::write(path, bytes)
    }

    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        std::fs::read(path)
    }

    fn size(&self, path: &str) -> io::Result<u64> {
        std::fs::metadata(path).map(|metadata| metadata.len())
    }

    fn remove_file(&self, path: &str) -> io::Result<()> {
        std::fs::remove_file(path)
    }

    fn remove_folder(&self, path: &str) -> io::Result<()> {
        std::fs::remove_dir(path)
    }

    fn windows_paths(&self) -> bool {
        cfg!(windows)
    }
}

/// The errors Windows has for a path with nothing at it, as Node sorts them. `io::ErrorKind::NotFound` also
/// covers a network drive that does not answer, and a file on one is not gone.
const WINDOWS_NOTHING_THERE: [i32; 7] = [
    2,    // ERROR_FILE_NOT_FOUND
    3,    // ERROR_PATH_NOT_FOUND
    15,   // ERROR_INVALID_DRIVE
    123,  // ERROR_INVALID_NAME
    161,  // ERROR_BAD_PATHNAME
    267,  // ERROR_DIRECTORY
    4392, // ERROR_INVALID_REPARSE_DATA
];

/// Whether the error says that nothing is at the path. A lock, a permission or a drive that does not answer
/// says nothing about that.
pub(crate) fn nothing_there(error: &io::Error, windows: bool) -> bool {
    match error.raw_os_error() {
        Some(code) if windows => WINDOWS_NOTHING_THERE.contains(&code),
        _ => matches!(
            error.kind(),
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
        ),
    }
}

/// The largest file that can be attached: 50 MB.
pub const MAX_ATTACHMENT_BYTES: u64 = 50 * 1024 * 1024;

#[must_use]
pub fn attachment_too_large_message(size_bytes: u64) -> String {
    #[expect(
        clippy::cast_precision_loss,
        reason = "the original's size is a double as well"
    )]
    let megabytes = round(size_bytes as f64 / 1024.0 / 1024.0);
    format!(
        "File too large ({}MB). Maximum attachment size is {}MB.",
        Number::new(megabytes),
        MAX_ATTACHMENT_BYTES / 1024 / 1024
    )
}

/// The media type a file's name says it holds, from its extension. Never what a sender claimed.
#[must_use]
pub fn media_type_for_filename(filename: &str) -> &'static str {
    let name = name_on_any_system(filename);
    // A name that only starts with a dot has no extension.
    let extension = match name.rfind('.') {
        None | Some(0) => "",
        Some(dot) => &name[dot + 1..],
    };
    match extension.to_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "pdf" => "application/pdf",
        "json" => "application/json",
        "xml" => "application/xml",
        "zip" => "application/zip",
        "gz" => "application/gzip",
        "tar" => "application/x-tar",
        "txt" | "log" => "text/plain",
        "md" => "text/markdown",
        "csv" => "text/csv",
        "html" => "text/html",
        "css" => "text/css",
        "js" => "text/javascript",
        "ts" => "text/typescript",
        "yaml" | "yml" => "text/yaml",
        _ => "application/octet-stream",
    }
}

/// A file read for attaching (`ReadFileResult`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileToAttach {
    pub filename: String,
    pub base64_data: String,
    pub media_type: &'static str,
    pub size_bytes: usize,
}

/// A file's bytes as an attachment. `named_path` gives its name and type. It may be a path on a host, so either
/// separator ends a folder.
#[must_use]
pub fn attachment_from_bytes(
    bytes: &[u8],
    named_path: &str,
    override_filename: Option<&str>,
) -> FileToAttach {
    let name = name_on_any_system(named_path);
    FileToAttach {
        filename: override_filename.unwrap_or(name).to_owned(),
        base64_data: to_base64(bytes),
        media_type: media_type_for_filename(name),
        size_bytes: bytes.len(),
    }
}

/// Reads a file on this computer for attaching.
///
/// # Errors
/// When it is too large, or the disk does not give it.
pub fn read_file_as_attachment(
    files: &dyn AttachmentFiles,
    path: &str,
    override_filename: Option<&str>,
) -> Result<FileToAttach> {
    let size = files.size(path)?;
    if size > MAX_ATTACHMENT_BYTES {
        return refused(attachment_too_large_message(size));
    }
    let name = override_filename.unwrap_or_else(|| base_name(path, files.windows_paths()));
    Ok(attachment_from_bytes(&files.read(path)?, path, Some(name)))
}

pub(crate) fn to_base64(bytes: &[u8]) -> String {
    STANDARD.encode(bytes)
}

/// `Buffer.from(text, 'base64')`: takes both alphabets, passes over any other character, and ends at the
/// first `=`. It never fails.
pub(crate) fn from_base64(text: &str) -> Vec<u8> {
    const LENIENT: GeneralPurpose = GeneralPurpose::new(
        &alphabet::STANDARD,
        GeneralPurposeConfig::new()
            .with_decode_allow_trailing_bits(true)
            .with_decode_padding_mode(DecodePaddingMode::RequireNone),
    );
    let mut characters: Vec<u8> = text
        .bytes()
        .take_while(|byte| *byte != b'=')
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

/// The longest name NTFS, APFS and ext4 all take.
const MAX_DISK_NAME_LENGTH: usize = 255;

/// The name an attachment gets on disk: its id, then its own name with only letters, digits, `.`, `_` and
/// `-`. A name that is too long is cut before its extension, which the system picks an app by.
///
/// This and [`sanitize_attachment_filename`] are `src/main/db/attachment-filename.ts`, which `config` owns.
/// That crate uses this one, so they can only be here, and it takes them from here.
#[must_use]
pub fn attachment_disk_name(id: &str, filename: &str) -> String {
    let name = format!("{id}_{}", sanitize_attachment_filename(filename));
    if name.len() <= MAX_DISK_NAME_LENGTH {
        return name;
    }
    let extension = name
        .rfind('.')
        .map(|dot| &name[dot..])
        .filter(|extension| extension.len() <= 16)
        .unwrap_or_default();
    format!(
        "{}{extension}",
        &name[..MAX_DISK_NAME_LENGTH - extension.len()]
    )
}

/// The name with `_` for every character that some file system refuses. A character outside the basic plane
/// becomes two, because the original replaces each of its UTF-16 units.
#[must_use]
pub fn sanitize_attachment_filename(filename: &str) -> String {
    let mut name = String::with_capacity(filename.len());
    for character in filename.chars() {
        if character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-') {
            name.push(character);
        } else {
            name.push_str(if character.len_utf16() == 2 {
                "__"
            } else {
                "_"
            });
        }
    }
    name
}

#[cfg(test)]
mod tests {
    use kangentic_port_fixtures::load;

    use super::*;

    const CRATE: &str = env!("CARGO_MANIFEST_DIR");

    #[test]
    fn names_a_media_type() {
        for case in load(CRATE, "media-type-for-filename") {
            case.assert_returns(&media_type_for_filename(&case.argument::<String>(0)));
        }
    }

    #[test]
    fn names_a_file_on_disk() {
        for case in load(CRATE, "attachment-disk-name") {
            let (id, filename): (String, String) = (case.argument(0), case.argument(1));
            case.assert_returns(&attachment_disk_name(&id, &filename));
        }
    }

    #[test]
    fn decodes_what_node_decodes() {
        for case in load(CRATE, "from-base64") {
            case.assert_returns(&from_base64(&case.argument::<String>(0)));
        }
    }

    #[test]
    fn makes_an_attachment_of_bytes() {
        for case in load(CRATE, "attachment-from-bytes") {
            let (bytes, path, name): (Vec<u8>, String, Option<String>) =
                (case.argument(0), case.argument(1), case.argument(2));
            case.assert_returns(&attachment_from_bytes(&bytes, &path, name.as_deref()));
        }
    }

    #[test]
    fn says_how_large_a_file_may_be() {
        for case in load(CRATE, "attachment-too-large-message") {
            case.assert_returns(&attachment_too_large_message(case.argument(0)));
        }
    }

    /// Node calls only the first two of these `ENOENT`. Rust calls 53 `NotFound` as well.
    #[test]
    fn only_a_missing_path_is_nothing_there() {
        for (code, missing) in [
            (2, true),
            (267, true),
            (5, false),  // ERROR_ACCESS_DENIED
            (32, false), // ERROR_SHARING_VIOLATION
            (53, false), // ERROR_BAD_NETPATH
        ] {
            let error = io::Error::from_raw_os_error(code);
            assert_eq!(nothing_there(&error, true), missing, "{code}");
        }
        for (kind, missing) in [
            (io::ErrorKind::NotFound, true),
            (io::ErrorKind::NotADirectory, true),
            (io::ErrorKind::PermissionDenied, false),
        ] {
            assert_eq!(nothing_there(&kind.into(), false), missing, "{kind}");
        }
    }
}
