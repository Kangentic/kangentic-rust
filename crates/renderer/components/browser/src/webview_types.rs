//! The page of a Browser pane, as the screens see it: the original's `<webview>` element.
//!
//! There it is an element of the app's own page. Here it is a window of its own that lies over the app's page, so
//! [`Webview`] also says where that window goes and what of it is cut out. Whoever starts the app gives a
//! [`Webviews`], with no decision in it.

use std::rc::Rc;

use kangentic_ui_stores_board::Subscription;
pub use kangentic_ui_stores_board::window::Answer;
pub use kangentic_ui_utils_board::page::Rect;
use serde_json::Value;

/// The name of the error for a script the host gave up on. Every other error means that the script failed or that its
/// page is gone.
pub const SCRIPT_TIMEOUT: &str = "TimeoutError";

/// A picture of the page.
#[derive(Debug, Clone, PartialEq)]
pub struct GuestImage {
    /// A PNG as a data URL. It ends after the comma when there was nothing to see.
    pub data_url: String,
    pub width: f64,
    pub height: f64,
}

/// A turn of the wheel. The page scrolls what is under the point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WheelInput {
    /// From the pane's corner in the app's pixels, whatever the page's zoom is.
    pub x: f64,
    pub y: f64,
    pub delta_x: f64,
    pub delta_y: f64,
    pub shift: bool,
}

/// What a page tells. The names are those of the original's events.
#[derive(Debug, Clone, PartialEq)]
pub enum WebviewEvent {
    DomReady,
    DidNavigate,
    DidNavigateInPage,
    DidStopLoading,
    /// The page's process ended, with the browser's word for why.
    RenderProcessGone {
        reason: Option<String>,
    },
    /// The page closes itself: `window.close()`.
    Close,
    /// The page is gone for good, and this handle with it.
    Destroyed,
    /// The mouse came over the pane's window, or left it. The app's page hears nothing of a mouse that is there.
    PointerOver(bool),
}

/// The color over the page while an agent drives it. The page's window is above everything of this page, so the color
/// this page draws there does not reach it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageTint {
    /// Red, green and blue.
    pub color: [u8; 3],
    /// 0 for none.
    pub opacity: f64,
    /// How long it takes to get there, in milliseconds.
    pub fade_ms: u32,
}

impl PageTint {
    /// As the layer of `agent_layers`, which shows wherever a picture stands in for the page.
    #[must_use]
    pub const fn of_agent(is_driving: bool, is_stopped: bool) -> Self {
        let (opacity, fade_ms) = match (is_driving, is_stopped) {
            (true, _) => (0.26, 200),
            (false, true) => (0.0, 100),
            (false, false) => (0.0, 500),
        };
        Self {
            color: [113, 113, 122],
            opacity,
            fade_ms,
        }
    }
}

/// Where the pane's window is and how it behaves. Each one replaces the last whole.
#[derive(Debug, Clone, PartialEq)]
pub struct PanePlace {
    /// In the app's window.
    pub bounds: Rect,
    /// Parts of the app's window that show through the pane and get the mouse.
    pub cuts: Vec<Rect>,
    /// A window that does not show goes on running its page.
    pub is_shown: bool,
    /// Whether the user's mouse reaches the page. An agent's always does.
    pub takes_input: bool,
    pub tint: PageTint,
}

/// What a pane opens with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebviewSetup {
    pub src: String,
    /// Names the cookie jar.
    pub partition: String,
    /// `allowpopups`: whether the page may open windows.
    pub allows_popups: bool,
    /// `plugins`: the viewer of PDF files is one.
    pub plugins: bool,
    /// The project and the owner key of a task or a Command Terminal. A page of theirs lives on when its browser moves to
    /// another window. None for a page that ends with its element.
    pub owner: Option<(String, String)>,
    /// `src` is a link that somebody clicked, so it loads in a page that lives on too.
    pub loads_src: bool,
}

/// Opens pages.
pub trait Webviews {
    /// The window is out of sight until it is placed. It is there until [`Webview::close`].
    fn open(&self, setup: WebviewSetup) -> Rc<dyn Webview>;
}

/// One page. An answer has been asked for when the function returns, and nobody has to wait for it.
pub trait Webview {
    fn load_url(&self, url: &str) -> Answer<()>;
    fn reload(&self);
    fn go_back(&self);
    fn go_forward(&self);

    // What the page last said about itself. Before it is there, `None` or no: the original throws then.
    fn can_go_back(&self) -> bool;
    fn can_go_forward(&self) -> bool;
    fn url(&self) -> Option<String>;
    /// The number the main process knows the page by.
    fn web_contents_id(&self) -> Option<i64>;

    /// A picture of what shows. It works for a window that is out of sight too.
    fn capture_page(&self) -> Answer<GuestImage>;
    /// A picture of the page as a data URL, to show in its place while the app has something over all of it.
    /// `None` when there is none to have, and the page is then only taken away. The original has no such call.
    fn still_picture(&self) -> Answer<Option<String>>;
    /// Runs a script in the page and waits for its answer, however long that takes. A host that cannot wait for ever
    /// fails with [`SCRIPT_TIMEOUT`], which says nothing about the page.
    fn run_script(&self, script: &str) -> Answer<Value>;
    /// Turns the wheel over the page, as the user does.
    fn send_wheel(&self, input: WheelInput);
    /// False when the page cannot take it yet, where the original's call throws.
    #[must_use]
    fn set_zoom_factor(&self, factor: f64) -> bool;

    /// Calls `listener` for each event until what comes back is dropped.
    fn hear(&self, listener: Rc<dyn Fn(&WebviewEvent)>) -> Subscription;

    /// The element that stands where the page goes. In the original it is the page, and some of the app's code asks
    /// the page through it.
    fn attach(&self, _element: &web_sys::Element) {}

    fn place(&self, place: &PanePlace);

    /// Ends the page, which then tells no [`WebviewEvent::Destroyed`]. Work that still holds this handle gets a
    /// failure for each call.
    fn close(&self);
}
