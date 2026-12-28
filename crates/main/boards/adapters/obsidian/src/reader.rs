//! Reads everything a source covers: `vault-reader.ts`.

use std::path::{Path, PathBuf};

use kangentic_i18n::{Text, text};
use serde::Serialize;

use super::checklist::map_checklist;
use super::embeds::{EmbeddedFile, VaultIndex};
use super::notes::map_note;
use super::vault::{VaultFiles, find_vault_root, read_snapshot, resolve};
use crate::error::BoardError;

/// `VaultItem`: a note or a checkbox.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct VaultItem {
    pub(super) external_id: String,
    pub(super) title: String,
    pub(super) body: String,
    pub(super) labels: Vec<String>,
    pub(super) priority_name: Option<String>,
    pub(super) state: String,
    pub(super) state_order: Option<usize>,
    pub(super) closed: bool,
    pub(super) note_vault_path: String,
    pub(super) display_text: String,
    pub(super) embedded_files: Vec<EmbeddedFile>,
    pub(super) skipped_embed_count: usize,
    pub(super) created_at: String,
    pub(super) updated_at: String,
}

/// `VaultItemKind`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum VaultItemKind {
    Notes,
    Checklist,
}

/// `VaultRead`
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct VaultRead {
    pub(super) vault_root: PathBuf,
    pub(super) items: Vec<VaultItem>,
}

/// The vault this folder is in, or what is wrong with the folder.
fn vault_of(files: &dyn VaultFiles, folder: &str) -> Result<(PathBuf, PathBuf), Text> {
    if !files.is_folder(Path::new(folder)) {
        return Err(text!("Folder not found: {folder}", folder = folder));
    }
    let resolved = resolve(folder);
    match find_vault_root(files, &resolved) {
        Some(vault_root) => Ok((vault_root, resolved)),
        None => Err(text!("Not in a vault: {folder}", folder = folder)),
    }
}

/// `folderProblem`: what to tell the user about this folder.
pub(super) fn folder_problem(files: &dyn VaultFiles, folder: &str) -> Option<String> {
    vault_of(files, folder).err().map(|problem| problem.show())
}

/// `readVaultItems`. It blocks until the whole vault is read.
pub(super) fn read_vault_items(
    files: &dyn VaultFiles,
    folder: &str,
    kind: VaultItemKind,
) -> Result<VaultRead, BoardError> {
    let (vault_root, folder) =
        vault_of(files, folder).map_err(|problem| BoardError::Refusal(problem.english()))?;
    let snapshot = read_snapshot(files, &vault_root, &folder);
    let mut index = VaultIndex::new(snapshot.files);
    let mut items = Vec::new();
    for note in &snapshot.notes {
        match kind {
            VaultItemKind::Notes => items.extend(map_note(files, note, &mut index, &vault_root)),
            VaultItemKind::Checklist => {
                items.extend(map_checklist(files, note, &mut index, &vault_root))
            }
        }
    }
    Ok(VaultRead { vault_root, items })
}
