//! What the viewer needs from the browser, and what the browser tells it.

use std::fmt::Debug;

use kangentic_shared_content::keybindings::combo_match::ComboKeyState;
use kangentic_shared_types::Number;
use serde::Serialize;

use crate::loose::Loose;
use crate::view_math::Size;

/// The elements `index.html` holds, and the two every page has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Part {
    /// `<html>`, whose attributes say how far the viewer is.
    Root,
    Body,
    Canvas,
    /// Everything on the canvas. The view moves it and scales it.
    Layer,
    /// The dots of the canvas in the accent, over its gray ones and behind the boards.
    DesignerDots,
    /// The edge in the accent around everything, for a page that is a window over the app's.
    DesignerEdge,
    /// The frame a PDF is shown in.
    Document,
}

/// Where an element is on screen.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Bounds {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

impl Bounds {
    #[must_use]
    pub fn right(&self) -> f64 {
        self.left + self.width
    }

    #[must_use]
    pub fn bottom(&self) -> f64 {
        self.top + self.height
    }
}

/// Each timer the viewer runs. Starting one again puts it off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Timer {
    /// The view has rested, so the waiting `next()` may hear of it.
    ViewRest,
    /// `next()` answers with no events.
    NextPoll,
    /// The pointer has rested on a button of a board's tab.
    Tip,
    /// A click was no double click.
    ViewClick,
    /// A live board has had its time to answer a click. It holds the click's number.
    LivePress(u32),
    /// The boards before the shown version go.
    Leaving,
    /// A show has waited long enough for its digests. It holds the show's number.
    Digests(u32),
    /// A picture's board has had its time to say its height.
    StillHeight,
    /// The sign that the Designer works has faded out.
    DesignerFade,
}

/// A file the viewer fetches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fetch {
    /// `canvas.json`, for the show with this number.
    Manifest(u32),
    /// The digest with this number.
    Digest(u32),
}

/// What a fetch brought. `None` when it never got an answer, or its body was cut off. The text is the body of
/// an answer whose status is a success, and empty for any other.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fetched {
    pub status: u16,
    pub text: String,
}

/// The browser, as the viewer uses it. A type that has it makes no decision of its own.
pub trait Page: 'static {
    type Node: Clone + PartialEq + Debug + 'static;
    /// The window a message came from.
    type Window;

    fn part(&self, part: Part) -> Self::Node;
    fn create(&self, tag: &str) -> Self::Node;
    fn create_svg(&self, tag: &str) -> Self::Node;
    fn append(&self, parent: &Self::Node, child: &Self::Node);
    fn append_text(&self, parent: &Self::Node, text: &str);
    /// Removes every child.
    fn clear(&self, node: &Self::Node);
    fn remove(&self, node: &Self::Node);
    fn children(&self, node: &Self::Node) -> Vec<Self::Node>;
    fn parent(&self, node: &Self::Node) -> Option<Self::Node>;
    fn contains(&self, ancestor: &Self::Node, node: &Self::Node) -> bool;
    fn is_connected(&self, node: &Self::Node) -> bool;
    /// The nearest element with a class, from the node itself upward.
    fn closest(&self, node: &Self::Node, class: &str) -> Option<Self::Node>;
    /// The first element under a node, in document order, that a CSS selector matches.
    fn find(&self, node: &Self::Node, selector: &str) -> Option<Self::Node>;
    /// Whether [`Page::move_before`] can move a frame without loading it again.
    fn can_move(&self) -> bool;
    fn move_before(&self, parent: &Self::Node, node: &Self::Node, before: Option<&Self::Node>);

    fn attribute(&self, node: &Self::Node, name: &str) -> Option<String>;
    fn set_attribute(&self, node: &Self::Node, name: &str, value: &str);
    fn remove_attribute(&self, node: &Self::Node, name: &str);
    /// Sets one CSS property in the element's own style. An empty value takes it away.
    fn set_style(&self, node: &Self::Node, property: &str, value: &str);

    fn client_size(&self, node: &Self::Node) -> Size;
    fn offset_size(&self, node: &Self::Node) -> Size;
    fn bounds(&self, node: &Self::Node) -> Bounds;
    fn window_size(&self) -> Size;

    /// Focuses an element, and does not scroll to it.
    fn focus(&self, node: &Self::Node);
    fn focused(&self) -> Option<Self::Node>;
    /// Whether focus came by the keyboard, so it is drawn.
    fn is_focus_visible(&self, node: &Self::Node) -> bool;
    fn capture_pointer(&self, pointer: i32);

    /// Tells the viewer what happens to a board's button, as [`ButtonEvent`]s.
    fn watch_button(&self, button: &Self::Node);
    /// Tells the viewer when a frame has loaded, the first time.
    fn watch_frame(&self, frame: &Self::Node);
    fn is_window_of(&self, window: &Self::Window, frame: &Self::Node) -> bool;
    /// Hands a click to the page in a frame, as [`PRESS_KEY`].
    fn post_press(&self, frame: &Self::Node, press: &BoardPress);
    fn is_frame(&self, node: &Self::Node) -> bool;

    fn start_timer(&self, timer: Timer, milliseconds: f64);
    fn stop_timer(&self, timer: Timer);
    /// Calls the viewer's `on_frame` before the next paint.
    fn request_frame(&self);
    fn cancel_frame(&self);
    /// Calls `then` once what is on the page now has been painted.
    fn after_paint(&self, then: Box<dyn FnOnce()>);
    /// `performance.now()`.
    fn now(&self) -> f64;
    /// `Date.now()`, the only clock that a page in a frame shares with this one.
    fn wall_clock(&self) -> f64;

    /// Fetches past the cache when `fresh`, else asks whether the cached one still holds. The viewer hears
    /// through `on_fetched`.
    fn fetch(&self, url: &str, fresh: bool, fetch: Fetch);
    /// Decodes an `<img>`, then calls the viewer's `on_picture` with this number. A picture that cannot be
    /// decoded says nothing.
    fn decode(&self, image: &Self::Node, request: u32);

    /// One parameter of the page's address.
    fn query(&self, name: &str) -> Option<String>;
    /// An address relative to the page's own.
    fn resolve(&self, relative: &str) -> String;
    fn prefers_reduced_motion(&self) -> bool;
    /// Puts every CSS animation in an element in step with the clock, and lets its new style land now.
    fn anchor_breath(&self, node: &Self::Node);
    /// `CSS.supports('color', text)`.
    fn supports_color(&self, text: &str) -> bool;
}

/// What the page does with an event after the viewer has read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Verdict {
    /// The browser does not do its own thing.
    pub prevent: bool,
    /// Nothing further out hears it.
    pub stop: bool,
}

impl Verdict {
    pub const PASS: Self = Self {
        prevent: false,
        stop: false,
    };
    pub const PREVENT: Self = Self {
        prevent: true,
        stop: false,
    };
    pub const TAKE: Self = Self {
        prevent: true,
        stop: true,
    };
}

/// What happened to a button of a board's tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonEvent {
    Click,
    PointerEnter,
    PointerLeave,
    PointerDown,
    Focus,
    Blur,
    KeyDown { is_escape: bool },
}

#[derive(Debug, Clone, PartialEq)]
pub struct PointerEvent<Node> {
    pub target: Node,
    pub pointer: i32,
    pub button: i16,
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WheelEvent {
    pub turn: kangentic_shared_content::artifacts::view_zoom::WheelTurn,
    /// Ctrl or Cmd is held, or the touchpad is pinched.
    pub zooms: bool,
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyEvent {
    pub keys: ComboKeyState,
    pub repeat: bool,
    pub on_button: bool,
}

/// What `window.__kngViewer` does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Show,
    Next,
    GetView,
    SetView,
    Reset,
    FitView,
    FitWidth,
    SetInsets,
    ZoomBy,
    SetLive,
    SetTheme,
    SetMarking,
    SetTool,
    SetToolKeys,
    SetViewOnly,
    SetDesignerWorking,
    SetDesignerEdge,
    ShowPicture,
    SetMarks,
    MarkPlaces,
    GlideTo,
    ShowMarks,
    ReturnFromMarks,
}

impl Command {
    pub const ALL: [Self; 23] = [
        Self::Show,
        Self::Next,
        Self::GetView,
        Self::SetView,
        Self::Reset,
        Self::FitView,
        Self::FitWidth,
        Self::SetInsets,
        Self::ZoomBy,
        Self::SetLive,
        Self::SetTheme,
        Self::SetMarking,
        Self::SetTool,
        Self::SetToolKeys,
        Self::SetViewOnly,
        Self::SetDesignerWorking,
        Self::SetDesignerEdge,
        Self::ShowPicture,
        Self::SetMarks,
        Self::MarkPlaces,
        Self::GlideTo,
        Self::ShowMarks,
        Self::ReturnFromMarks,
    ];

    /// Its name on `window.__kngViewer`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Show => "show",
            Self::Next => "next",
            Self::GetView => "getView",
            Self::SetView => "setView",
            Self::Reset => "reset",
            Self::FitView => "fitView",
            Self::FitWidth => "fitWidth",
            Self::SetInsets => "setInsets",
            Self::ZoomBy => "zoomBy",
            Self::SetLive => "setLive",
            Self::SetTheme => "setTheme",
            Self::SetMarking => "setMarking",
            Self::SetTool => "setTool",
            Self::SetToolKeys => "setToolKeys",
            Self::SetViewOnly => "setViewOnly",
            Self::SetDesignerWorking => "setDesignerWorking",
            Self::SetDesignerEdge => "setDesignerEdge",
            Self::ShowPicture => "showPicture",
            Self::SetMarks => "setMarks",
            Self::MarkPlaces => "markPlaces",
            Self::GlideTo => "glideTo",
            Self::ShowMarks => "showMarks",
            Self::ReturnFromMarks => "returnFromMarks",
        }
    }

    /// Whether it answers with a promise.
    #[must_use]
    pub const fn answers_later(self) -> bool {
        matches!(
            self,
            Self::Show | Self::Next | Self::ShowMarks | Self::SetDesignerEdge
        )
    }
}

/// A command's answer, or `None` for one that returns nothing.
pub type Reply = Option<serde_json::Value>;

/// Takes an answer that may come later.
pub type Answer = Box<dyn FnOnce(serde_json::Value)>;

/// The keys the viewer reads in a message a board's page posted.
pub const MESSAGE_KEYS: [&str; 6] = [
    "kngBoardPainted",
    "kngBoardColor",
    "kngBoardHeight",
    "kngOwnChange",
    GESTURE_KEY,
    PRESSED_KEY,
];

/// The key whose value holds others.
pub const GESTURE_KEY: &str = "kngGesture";

/// The keys the viewer reads in a gesture.
pub const GESTURE_KEYS: [&str; 6] = ["kind", "dx", "dy", "deltaY", "x", "y"];

/// The key under which a live board answers a click it was handed. Its value holds others too.
pub const PRESSED_KEY: &str = "kngPressed";

/// The keys the viewer reads in such an answer.
pub const PRESSED_KEYS: [&str; 3] = ["id", "found", "field"];

/// The key under which a click is handed to a live board.
pub const PRESS_KEY: &str = "kngPress";

/// A click for a live board's page, which presses what is there itself.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct BoardPress {
    pub id: u32,
    /// On the board's page.
    pub x: Number,
    pub y: Number,
    /// Which click of a row it is.
    pub count: i32,
    /// The board leaves a click alone that it reads after this, on [`Page::wall_clock`].
    pub until: Number,
    /// Its frame has the keyboard, so a field can take it.
    pub focused: bool,
}

impl BoardPress {
    /// What the board's page is sent.
    #[must_use]
    pub fn message(&self) -> serde_json::Value {
        serde_json::json!({ PRESS_KEY: self })
    }
}

/// What a page posted, and the window that did.
#[derive(Debug)]
pub struct Message<Window> {
    pub source: Window,
    pub data: Loose,
}
