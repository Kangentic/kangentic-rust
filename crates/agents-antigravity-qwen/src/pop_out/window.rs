//! What the manager needs of the window library and of the app.

use std::rc::Rc;

use kangentic_shared_domain::pop_out::WindowSize;
use kangentic_shared_types::PopOutKind;
use serde_json::Value;
use thiserror::Error;

/// A place on the desktop, in the pixels of a display at scale 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Display {
    pub bounds: Rect,
    /// Without the taskbar, the Dock or the menu bar.
    pub work_area: Rect,
}

/// Where the user left a kind's window last.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SavedBounds {
    pub bounds: Rect,
    pub maximized: bool,
}

/// The window library refused.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct WindowError(pub String);

/// The page a window loads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PopOutPage {
    /// The development server's, with the kind behind the `#`.
    Url(String),
    /// A file of the app, with `hash` behind the `#`.
    File { path: String, hash: String },
}

/// A window to build. It has no title bar of the system, and stays hidden until it is asked to show.
#[derive(Debug, Clone, PartialEq)]
pub struct NewWindow {
    pub kind: PopOutKind,
    pub title: String,
    /// The path of the image in the taskbar.
    pub icon: String,
    /// The window library chooses when there is none.
    pub position: Option<(f64, f64)>,
    pub size: (f64, f64),
    pub min_size: WindowSize,
    pub background_color: String,
    /// Where macOS draws its three buttons.
    pub traffic_light_position: Option<(u32, u32)>,
    pub preload_path: String,
    /// Whether its page may show other web pages.
    pub shows_web_pages: bool,
    /// Tell the page which window it is in.
    pub additional_arguments: Vec<String>,
}

/// Whatever a message can be sent to: the main window, or one of these.
pub trait MessageTarget {
    fn is_destroyed(&self) -> bool;
    fn send(&self, channel: &str, args: &[Value]);
}

/// One window. A call on a destroyed one does nothing.
pub trait PopOutWindow: MessageTarget {
    /// Names the window's page. No other window ever has the same.
    fn web_contents_id(&self) -> u32;

    fn is_minimized(&self) -> bool;
    /// For [`PopOutApp::save_bounds`]. The manager does not ask.
    fn is_maximized(&self) -> bool;
    fn restore(&self);
    fn focus(&self);
    fn show(&self);
    /// Shows it without raising it or taking the keyboard.
    fn show_inactive(&self);
    /// `show_minimized_inactive` of `kangentic-app-config`
    fn show_minimized_inactive(&self);
    fn maximize(&self);
    fn set_icon(&self, path: &str);

    fn set_title(&self, title: &str) -> Result<(), WindowError>;
    fn set_background_color(&self, color: &str) -> Result<(), WindowError>;
    fn bounds(&self) -> Result<Rect, WindowError>;
    fn set_bounds(&self, bounds: Rect) -> Result<(), WindowError>;
    fn set_position(&self, x: f64, y: f64) -> Result<(), WindowError>;

    /// Starts to load. A failure comes as [`WindowEvent::FailedLoading`]. No event of the window comes before this
    /// returned: the manager does not know yet what the window is for.
    fn load(&self, page: PopOutPage);
    fn is_loading_main_frame(&self) -> bool;

    /// Closes it as the user would.
    fn close(&self);
    fn destroy(&self);
}

/// What happens to a window.
#[derive(Debug, Clone, PartialEq)]
pub enum WindowEvent {
    /// The page painted for the first time.
    ReadyToShow,
    FinishedLoading,
    StartedNavigation {
        is_main_frame: bool,
        /// Only the part behind the `#` changed, or the page's own history did.
        is_same_document: bool,
    },
    FailedLoading {
        /// Chromium's code.
        error_code: i32,
        description: String,
        url: String,
        is_main_frame: bool,
    },
    /// The process that draws the page died.
    RendererGone,
    /// A right click, with what was under it.
    ContextMenu(Value),
    Moved,
    Resized,
    /// Another window has the keyboard now.
    Blurred,
    Closed,
}

/// The window library.
pub trait WindowSystem {
    /// No event of the window comes before this returned.
    fn create(&self, window: NewWindow) -> Result<Rc<dyn PopOutWindow>, WindowError>;

    fn displays(&self) -> Result<Vec<Display>, WindowError>;

    /// The work area of the display that holds most of `bounds`.
    fn work_area_matching(&self, bounds: Rect) -> Result<Rect, WindowError>;

    /// The display platform the windows are made for, such as `x11` or `wayland`: the value of Electron's
    /// `ozone-platform` switch in the original.
    fn display_platform(&self) -> String;
}

/// What the app does for these windows as for its main one. Where it needs more of a window than
/// [`PopOutWindow`] has, it finds its own by [`PopOutWindow::web_contents_id`].
pub trait PopOutApp {
    /// `resolveIconPath` of `src/main/window-utils.ts`
    fn icon_path(&self) -> String;

    /// `resolveBackgroundColor` of `src/main/window-utils.ts`: the theme's color.
    fn background_color(&self) -> String;

    /// `resolveRendererIndexPath` of `src/main/window-utils.ts`
    fn renderer_index_path(&self, vite_name: &str) -> String;

    /// `resolvePopOutBounds` of `src/main/window-utils.ts`
    fn saved_bounds(&self, kind: PopOutKind) -> Option<SavedBounds>;

    /// `savePopOutBounds` of `src/main/window-utils.ts`, with the app's one `ConfigManager`. A second one would
    /// write its own old copy of the other settings.
    fn save_bounds(&self, kind: PopOutKind, window: &dyn PopOutWindow);

    /// `applyDevTaskbarIdentity` of `src/main/window-utils.ts`
    fn apply_dev_taskbar_identity(&self, window: &dyn PopOutWindow);

    /// `mirrorRendererConsole` of `src/main/diagnostics/log-mirror.ts`
    fn mirror_renderer_console(&self, window: &dyn PopOutWindow);

    /// `showTextContextMenu` of `src/main/text-context-menu.ts`
    fn show_text_context_menu(&self, window: &dyn PopOutWindow, params: &Value);

    /// `ErrorReporting::is_active` of `kangentic-analytics-push`
    fn is_error_reporting_active(&self) -> bool;

    /// `track_feature_used(AnalyticsFeature::PopoutWindow)` of `kangentic-analytics-push`
    fn track_pop_out_opened(&self);
}
