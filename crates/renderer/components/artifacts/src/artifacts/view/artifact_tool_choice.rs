//! The tool a canvas opens with, and the shortcuts of the toolbar.

use kangentic_shared_content::artifacts::viewer_protocol::{
    ViewerPressedTool, ViewerTool, ViewerZoomKey,
};

use crate::app::Storage;

const STORAGE_KEY: &str = "kng-artifact-tool";

/// The tool the person left it on, else Draw.
#[must_use]
pub fn read_artifact_tool(storage: &dyn Storage) -> ViewerTool {
    match storage.read(STORAGE_KEY).as_deref() {
        // A tool that is gone. Select took its place.
        Some("box") => ViewerTool::Select,
        Some(stored) => ViewerTool::ALL
            .iter()
            .copied()
            .find(|tool| tool.as_str() == stored)
            .unwrap_or(ViewerTool::Draw),
        None => ViewerTool::Draw,
    }
}

pub fn store_artifact_tool(storage: &dyn Storage, tool: ViewerTool) {
    storage.write(STORAGE_KEY, tool.as_str());
}

/// Pressing the lit tool turns it off.
#[must_use]
pub fn next_artifact_tool(current: ViewerTool, pressed: ViewerPressedTool) -> ViewerTool {
    let pressed = ViewerTool::from(pressed);
    if current == pressed {
        ViewerTool::None
    } else {
        pressed
    }
}

/// The shortcut of a tool.
#[must_use]
pub const fn artifact_tool_key(tool: ViewerPressedTool) -> &'static str {
    match tool {
        ViewerPressedTool::Draw => "artifacts.toolDraw",
        ViewerPressedTool::Select => "artifacts.toolSelect",
    }
}

/// The shortcut of a button of the zoom control.
#[must_use]
pub const fn artifact_zoom_key(key: ViewerZoomKey) -> &'static str {
    match key {
        ViewerZoomKey::Reset => "artifacts.zoomReset",
        ViewerZoomKey::Width => "artifacts.fitWidth",
        ViewerZoomKey::View => "artifacts.fitView",
    }
}
