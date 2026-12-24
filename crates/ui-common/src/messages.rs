//! What the components ask the core.

use dioxus::prelude::*;
use kangentic_core_link::Request;
use kangentic_shared_types::ipc;
use kangentic_ui_kit::link::Core;
use serde::{Deserialize, Serialize};

/// `shell.openExternal`: opens a link in the default browser.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpenExternal {
    pub url: String,
}

impl Request for OpenExternal {
    const NAME: &'static str = ipc::SHELL_OPEN_EXTERNAL;
    type Answer = ();
}

/// Opens a link in the default browser and does not wait: `void window.electronAPI.shell.openExternal(url)`.
pub fn open_external(core: &Core, url: String) {
    let core = core.clone();
    spawn(async move {
        if let Err(error) = core.request(&OpenExternal { url }).await {
            // As in the original, nobody hears of it. The core has reported it.
            tracing::warn!(%error, "a link did not open");
        }
    });
}
