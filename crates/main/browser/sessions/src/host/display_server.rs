//! Which display server draws the app's windows on Linux.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DisplayServer {
    X11,
    Wayland,
    Other,
}

impl DisplayServer {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::X11 => "x11",
            Self::Wayland => "wayland",
            Self::Other => "other",
        }
    }
}

/// `platform` is the display platform the windows were made for: the value of Electron's `ozone-platform`
/// switch in the original.
#[must_use]
pub fn read_display_server(is_linux: bool, platform: &str) -> DisplayServer {
    match platform {
        "x11" if is_linux => DisplayServer::X11,
        "wayland" if is_linux => DisplayServer::Wayland,
        _ => DisplayServer::Other,
    }
}
