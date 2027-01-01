//! Whether a page can draw its terminals with WebGL.
//!
//! Until the GPU process has reported once, the engine says that WebGL is off, on every computer. So an
//! answer waits for that first report, for a while.

use std::time::Duration;

use kangentic_shared_types::GpuGraphicsStatus;
use tokio::sync::watch;

/// The words that mean a page gets no WebGL at all. A word nobody has measured counts as available, and so
/// does `unavailable_software`, with which a page still got a context.
const WEBGL_UNAVAILABLE_STATUSES: [&str; 4] = [
    "disabled_off",
    "disabled_off_ok",
    "unavailable_off",
    "unavailable_off_ok",
];

/// The word for a GPU process that did not report in time.
pub const WEBGL_STATUS_PENDING: &str = "pending";
/// The word for an app that draws without a GPU process.
pub const WEBGL_STATUS_SOFTWARE_RENDERING: &str = "software-rendering";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebglAvailability {
    pub is_available: bool,
    /// The engine's word, or one of the two above.
    pub status: String,
}

/// `resolveWebglAvailability(featureStatus)`, from the word the engine has for `webgl`.
#[must_use]
pub fn resolve_webgl_availability(webgl: Option<&str>) -> WebglAvailability {
    let status = webgl.unwrap_or("unknown");
    WebglAvailability {
        is_available: !WEBGL_UNAVAILABLE_STATUSES.contains(&status),
        status: status.to_owned(),
    }
}

/// `createWebglAvailabilityGate(options)`. Make it before the GPU process starts.
pub struct WebglAvailabilityGate {
    has_reported: watch::Sender<bool>,
    webgl_status: Box<dyn Fn() -> Option<String> + Send + Sync>,
    timeout: Duration,
}

impl WebglAvailabilityGate {
    /// `webgl_status` reads the engine's word for `webgl`. An answer waits no longer than `timeout`.
    #[must_use]
    pub fn new(
        webgl_status: impl Fn() -> Option<String> + Send + Sync + 'static,
        timeout: Duration,
    ) -> Self {
        Self {
            has_reported: watch::Sender::new(false),
            webgl_status: Box::new(webgl_status),
            timeout,
        }
    }

    /// The GPU process reported: Electron's `gpu-info-update`.
    pub fn note_gpu_report(&self) {
        self.has_reported.send_replace(true);
    }

    /// The word as it is now, once the GPU process has reported.
    pub async fn read(&self) -> WebglAvailability {
        let mut has_reported = self.has_reported.subscribe();
        let report = has_reported.wait_for(|has_reported| *has_reported);
        let in_time = tokio::time::timeout(self.timeout, report).await;
        if in_time.is_err() {
            return WebglAvailability {
                is_available: true,
                status: WEBGL_STATUS_PENDING.to_owned(),
            };
        }
        resolve_webgl_availability((self.webgl_status)().as_deref())
    }
}

/// `readGpuGraphicsStatus(sources)`: the answer to `gpuHealth:status`. `take_notice` reads and clears the
/// notice about a start that turned the GPU off. It is asked after the wait, so two reads never both get it.
pub async fn read_gpu_graphics_status(
    software_rendering: bool,
    gate: &WebglAvailabilityGate,
    take_notice: impl FnOnce() -> bool,
) -> GpuGraphicsStatus {
    let webgl = if software_rendering {
        WebglAvailability {
            is_available: false,
            status: WEBGL_STATUS_SOFTWARE_RENDERING.to_owned(),
        }
    } else {
        gate.read().await
    };
    GpuGraphicsStatus {
        software_rendering,
        webgl_available: webgl.is_available,
        webgl_feature_status: webgl.status,
        notice_pending: take_notice(),
    }
}
