//! The uploads a phone names when it uses them.

use std::sync::Arc;

use indexmap::IndexSet;
use kangentic_mobile_protocol::wire::messages::CapabilityErrorCode;

use super::store::{StagedUpload, UploadStore};

/// Why the uploads cannot be used, in the words the phone is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum UploadRefusal {
    #[error("No such upload")]
    Unknown,
    #[error("The upload has not finished")]
    Incomplete,
}

impl UploadRefusal {
    #[must_use]
    pub const fn code(self) -> CapabilityErrorCode {
        match self {
            Self::Unknown => CapabilityErrorCode::UnknownUpload,
            Self::Incomplete => CapabilityErrorCode::UploadIncomplete,
        }
    }
}

/// The device's uploads in that project, one for each id however often it is named.
///
/// # Errors
/// At the first one that is missing, is another device's or project's, or is not whole. A call with no
/// project finds none.
pub fn resolve_finished_uploads(
    store: &UploadStore,
    upload_ids: &[String],
    device_id: &str,
    project_id: &str,
) -> Result<Vec<Arc<StagedUpload>>, UploadRefusal> {
    if project_id.is_empty() {
        return Err(UploadRefusal::Unknown);
    }
    let upload_ids: IndexSet<&String> = upload_ids.iter().collect();
    let resolved = upload_ids.into_iter().map(|upload_id| {
        let upload = store
            .resolve(upload_id, device_id, Some(project_id))
            .ok_or(UploadRefusal::Unknown)?;
        if upload.is_finished() {
            Ok(upload)
        } else {
            Err(UploadRefusal::Incomplete)
        }
    });
    resolved.collect()
}
