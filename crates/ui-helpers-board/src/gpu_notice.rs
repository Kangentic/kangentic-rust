//! The notice after a launch that turned graphics acceleration off.

use kangentic_i18n::t;
use kangentic_shared_types::GpuGraphicsStatus;
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GpuNotice {
    pub title: String,
    pub message: String,
}

#[must_use]
pub fn gpu_notice_title() -> String {
    t!("Graphics acceleration off")
}

#[must_use]
pub fn gpu_notice_message() -> String {
    t!("Repeated failures shut down your last run.")
}

/// The notice, when the user has not been told yet and the app still draws without the graphics card.
#[must_use]
pub fn resolve_gpu_notice(status: Option<&GpuGraphicsStatus>) -> Option<GpuNotice> {
    status
        .filter(|status| status.notice_pending && status.software_rendering)
        .map(|_| GpuNotice {
            title: gpu_notice_title(),
            message: gpu_notice_message(),
        })
}
