//! Finds a vault and reads the notes in it: `vault.ts`.
//!
//! A vault path is the path of a file from the vault's folder, with a `/` between its parts on every system.

use std::ffi::OsString;
use std::fs::{DirEntry, File, Metadata};
use std::io;
use std::path::{Component, Path, PathBuf, Prefix};
use std::time::{SystemTime, UNIX_EPOCH};

use kangentic_i18n::compare_text;

use crate::answer::parse_json;
use crate::js::to_iso_string;

const VAULT_MARKER: &str = ".obsidian";
/// A note over this size is left out.
pub(super) const MAX_NOTE_BYTES: u64 = 5 * 1024 * 1024;

/// What an entry of a folder is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaultEntryKind {
    /// A folder.
    Folder,
    /// A file.
    File,
    /// Something else, such as a link. It is passed over.
    Other,
}

impl VaultEntryKind {
    fn of(entry: &DirEntry) -> io::Result<Self> {
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt as _;
            if is_link(entry.metadata()?.file_attributes()) {
                return Ok(Self::Other);
            }
        }
        let kind = entry.file_type()?;
        Ok(if kind.is_dir() {
            Self::Folder
        } else if kind.is_file() {
            Self::File
        } else {
            Self::Other
        })
    }
}

/// Whether Node calls an entry with these attributes a link. That is every reparse point, and not only the
/// links Rust knows. A file that a cloud drive keeps elsewhere can be one.
#[cfg(windows)]
const fn is_link(attributes: u32) -> bool {
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

/// An entry of a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VaultEntry {
    /// Its name.
    pub name: String,
    /// What it is, without following a link.
    pub kind: VaultEntryKind,
}

/// What the file system knows about a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VaultFileStats {
    /// Its size.
    pub size: u64,
    /// When it was made, in milliseconds since 1970. `None` where the file system does not keep it.
    pub created: Option<i64>,
    /// When it was last changed.
    pub modified: i64,
}

/// The files of a vault. Nothing here writes one.
pub trait VaultFiles: Send + Sync {
    /// Whether there is a folder at this path.
    fn is_folder(&self, path: &Path) -> bool;

    /// Whether there is a file at this path, and not a link to one.
    fn is_file(&self, path: &Path) -> bool;

    /// What is in a folder.
    ///
    /// # Errors
    ///
    /// When it cannot be read.
    fn entries(&self, folder: &Path) -> io::Result<Vec<VaultEntry>>;

    /// The size and the times of a file.
    ///
    /// # Errors
    ///
    /// When it is not there.
    fn stats(&self, file: &Path) -> io::Result<VaultFileStats>;

    /// The bytes of a file.
    ///
    /// # Errors
    ///
    /// When it cannot be read.
    fn read(&self, file: &Path) -> io::Result<Vec<u8>>;

    /// The path with every link in it followed.
    ///
    /// # Errors
    ///
    /// When there is nothing at it.
    fn real_path(&self, path: &Path) -> io::Result<PathBuf>;
}

/// The real files.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemVaultFiles;

/// The nearest millisecond, which is what a `Date` of Node's file times holds.
fn milliseconds(time: SystemTime) -> i64 {
    let nanoseconds = match time.duration_since(UNIX_EPOCH) {
        Ok(since) => since.as_nanos().cast_signed(),
        Err(before) => -before.duration().as_nanos().cast_signed(),
    };
    i64::try_from((nanoseconds + 500_000).div_euclid(1_000_000)).unwrap_or_default()
}

impl VaultFiles for SystemVaultFiles {
    fn is_folder(&self, path: &Path) -> bool {
        path.is_dir()
    }

    fn is_file(&self, path: &Path) -> bool {
        path.symlink_metadata().is_ok_and(|found| found.is_file())
    }

    fn entries(&self, folder: &Path) -> io::Result<Vec<VaultEntry>> {
        let mut entries = folder
            .read_dir()?
            .map(|entry| {
                let entry = entry?;
                Ok(VaultEntry {
                    name: entry.file_name().to_string_lossy().into_owned(),
                    kind: VaultEntryKind::of(&entry)?,
                })
            })
            .collect::<io::Result<Vec<_>>>()?;
        // Windows lists a folder in order, and elsewhere Node sorts it.
        if !cfg!(windows) {
            entries.sort_by(|left, right| left.name.cmp(&right.name));
        }
        Ok(entries)
    }

    fn stats(&self, file: &Path) -> io::Result<VaultFileStats> {
        let found: Metadata = file.metadata()?;
        Ok(VaultFileStats {
            size: found.len(),
            created: found.created().ok().map(milliseconds),
            modified: milliseconds(found.modified()?),
        })
    }

    fn read(&self, file: &Path) -> io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        io::Read::read_to_end(&mut File::open(file)?, &mut bytes)?;
        Ok(bytes)
    }

    fn real_path(&self, path: &Path) -> io::Result<PathBuf> {
        path.canonicalize()
    }
}

/// `path.resolve(folder)`: the whole path, with no `.`, no `..` and no slash at its end.
pub(super) fn resolve(folder: &str) -> PathBuf {
    let whole = std::env::current_dir().unwrap_or_default().join(folder);
    let mut resolved = PathBuf::new();
    for part in whole.components() {
        match part {
            Component::Prefix(prefix) => {
                // Node writes the start of a shared folder with backslashes, whichever way it was typed.
                if let Prefix::UNC(server, share) = prefix.kind() {
                    let mut start = OsString::from(r"\\");
                    start.push(server);
                    start.push(r"\");
                    start.push(share);
                    resolved.push(start);
                } else {
                    resolved.push(part);
                }
            }
            Component::CurDir => {}
            Component::ParentDir => {
                resolved.pop();
            }
            part => resolved.push(part),
        }
    }
    resolved
}

/// `findVaultRoot`: the folder itself or the nearest one above it that Obsidian keeps its settings in.
pub(super) fn find_vault_root(files: &dyn VaultFiles, folder: &Path) -> Option<PathBuf> {
    folder
        .ancestors()
        .find(|folder| files.is_folder(&folder.join(VAULT_MARKER)))
        .map(Path::to_path_buf)
}

/// `fromVaultPath`
pub(super) fn from_vault_path(vault_root: &Path, vault_path: &str) -> PathBuf {
    let mut path = vault_root.to_path_buf();
    path.extend(vault_path.split('/'));
    path
}

/// `VaultNote`
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct VaultNote {
    pub(super) vault_path: String,
    pub(super) text: String,
    pub(super) created_at: String,
    pub(super) updated_at: String,
}

/// `VaultSnapshot`
#[derive(Debug, Default)]
pub(super) struct VaultSnapshot {
    /// The notes in the folder that was asked for.
    pub(super) notes: Vec<VaultNote>,
    /// Every file of the whole vault, because a note can show any of them.
    pub(super) files: Vec<String>,
}

/// `readTemplatesFolder`: where the vault keeps its templates, which are no notes.
fn templates_folder(files: &dyn VaultFiles, vault_root: &Path) -> Option<String> {
    let settings = files
        .read(&vault_root.join(VAULT_MARKER).join("templates.json"))
        .ok()?;
    let settings = parse_json(&String::from_utf8_lossy(&settings)).ok()?;
    let folder = settings["folder"].as_str()?.replace('\\', "/");
    Some(folder.trim_matches('/').to_owned()).filter(|folder| !folder.is_empty())
}

/// Whether the path is this folder or in it.
fn is_within(vault_path: &str, folder: &str) -> bool {
    vault_path
        .strip_prefix(folder)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// `readVaultSnapshot`. `scope` is the folder whose notes are wanted. A folder or a note that cannot be read
/// is passed over.
pub(super) fn read_snapshot(
    files: &dyn VaultFiles,
    vault_root: &Path,
    scope: &Path,
) -> VaultSnapshot {
    let templates = templates_folder(files, vault_root);
    let scope: Vec<_> = scope
        .strip_prefix(vault_root)
        .unwrap_or(Path::new(""))
        .iter()
        .map(|part| part.to_string_lossy())
        .collect();
    let scope = scope.join("/");
    let mut snapshot = VaultSnapshot::default();
    let mut pending = vec![(vault_root.to_path_buf(), String::new())];
    while let Some((folder, folder_path)) = pending.pop() {
        for VaultEntry { name, kind } in files.entries(&folder).unwrap_or_default() {
            if name.starts_with('.') || kind == VaultEntryKind::Other {
                continue;
            }
            let path = folder.join(&name);
            let vault_path = if folder_path.is_empty() {
                name
            } else {
                format!("{folder_path}/{name}")
            };
            if kind == VaultEntryKind::Folder {
                pending.push((path, vault_path));
                continue;
            }
            let is_wanted = vault_path.to_lowercase().ends_with(".md")
                && (scope.is_empty() || is_within(&vault_path, &scope))
                && !templates
                    .as_ref()
                    .is_some_and(|templates| is_within(&vault_path, templates));
            if is_wanted {
                snapshot.notes.extend(read_note(files, &vault_path, &path));
            }
            snapshot.files.push(vault_path);
        }
    }
    snapshot
        .notes
        .sort_by(|left, right| compare_text(&left.vault_path, &right.vault_path));
    snapshot
}

fn read_note(files: &dyn VaultFiles, vault_path: &str, path: &Path) -> Option<VaultNote> {
    let stats = files.stats(path).ok()?;
    if stats.size > MAX_NOTE_BYTES {
        return None;
    }
    let text = String::from_utf8_lossy(&files.read(path).ok()?).into_owned();
    let created = stats
        .created
        .filter(|created| *created > 0)
        .unwrap_or(stats.modified);
    Some(VaultNote {
        vault_path: vault_path.to_owned(),
        text,
        created_at: to_iso_string(created)?,
        updated_at: to_iso_string(stats.modified)?,
    })
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn passes_over_every_kind_of_link() {
        // A plain file, a folder, a symbolic link to a folder and a file of a cloud drive.
        let attributes = [0x20, 0x10, 0x410, 0x0050_1620];
        assert_eq!(attributes.map(is_link), [false, false, true, true]);
    }
}
