//! Deletes the uploads an earlier run of the app left behind.

use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;

use super::files::{UploadFiles, on_disk};
use super::names::{parse_upload_folder_name, uploads_root};
use super::store::{PASTED_MARKER, PASTED_UPLOAD_RETENTION_MS, UNUSED_UPLOAD_RETENTION_MS};
use kangentic_analytics::js;
use kangentic_analytics::outside::BoxError;

/// The project-ownership part's proof that this app's database owns a project's folder. Only that part may
/// implement it: the sweep deletes in the folder it names.
pub trait VerifiedOwnership {
    fn project_path(&self) -> &Path;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreeDeletion {
    Deleted,
    /// The app began to close, and the rest is still there.
    Stopped,
}

pub type DeletingTree<'a> =
    Pin<Box<dyn Future<Output = Result<TreeDeletion, BoxError>> + Send + 'a>>;

/// What the sweep takes from other parts of the app.
pub trait SweepOutside: Send + Sync {
    /// `isShuttingDown`
    fn is_shutting_down(&self) -> bool;

    /// `deleteTreeWithoutFollowingLinks`, which stops between two batches once the app is shutting down.
    fn delete_tree<'a>(&'a self, folder: &'a Path) -> DeletingTree<'a>;
}

async fn pasted_at(files: &Arc<dyn UploadFiles>, folder: &Path) -> Option<i64> {
    let marker = folder.join(PASTED_MARKER);
    let written = on_disk(files, move |files| files.read(&marker))
        .await
        .ok()?;
    js::parse_iso_time(js::trim(&String::from_utf8_lossy(&written)))
}

/// Deletes the project's uploads that are past their time, and answers how many. `holds_folder` is
/// [`super::store::UploadStore::holds_folder`]: what the store holds has a timer of its own there.
pub async fn sweep_expired_uploads(
    ownership: &(impl VerifiedOwnership + Sync + ?Sized),
    now_ms: i64,
    holds_folder: impl Fn(&str) -> bool + Send,
    files: &Arc<dyn UploadFiles>,
    outside: &dyn SweepOutside,
) -> usize {
    let root = uploads_root(ownership.project_path());
    let listed = root.clone();
    let Ok(names) = on_disk(files, move |files| files.names_in(&listed)).await else {
        return 0;
    };
    let mut removed = 0;
    for name in names {
        if outside.is_shutting_down() {
            return removed;
        }
        let Some(upload) = parse_upload_folder_name(&name).filter(|_| !holds_folder(&name)) else {
            continue;
        };
        let folder = root.join(&name);
        let is_expired = match pasted_at(files, &folder).await {
            Some(pasted_at) => now_ms - pasted_at >= PASTED_UPLOAD_RETENTION_MS,
            None => now_ms - upload.begun_at_ms >= UNUSED_UPLOAD_RETENTION_MS,
        };
        if !is_expired {
            continue;
        }
        match outside.delete_tree(&folder).await {
            Ok(TreeDeletion::Deleted) => removed += 1,
            Ok(TreeDeletion::Stopped) => {}
            Err(error) => tracing::warn!("[UPLOADS] Could not delete {name}: {error}"),
        }
    }
    removed
}
