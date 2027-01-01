//! The page the Artifacts view shows a version in: a canvas of boards, or a PDF.
//!
//! [`Viewer`] is the whole page as one state, over a [`Page`] that stands for the browser. Nothing in it
//! waits. What takes time, a fetch or a timer, comes back as a call: [`Viewer::on_fetched`],
//! [`Viewer::on_timer`].
//!
//! The browser can call back in the middle of a change, because focusing a button tells the one that lost
//! focus at once. The type that owns a viewer keeps such an event until the change is done. In 0.74.0 the
//! handler ran inside the change, and all it does is hide or show the tip of a button.

mod boards;
#[cfg(target_arch = "wasm32")]
mod browser;
mod designer;
#[cfg(test)]
mod fake;
mod input;
mod live_press;
mod mark_gestures;
mod marks;
mod page;
mod place;
mod queue;
mod requests;
mod show;
mod still;
mod tip;

use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use kangentic_shared_content::artifacts::local_artifacts::VersionDigest;
use kangentic_shared_content::artifacts::viewer_protocol::{
    ViewerEvent, ViewerInsets, ViewerMark, ViewerTool, ViewerViewState,
};
use kangentic_shared_types::{Number, ViewerFit};
use serde::Serialize;

use boards::{BoardFrame, Drawing, MountedBoard, ShownVersion};
#[cfg(target_arch = "wasm32")]
pub use browser::start;
use live_press::LivePresses;
use mark_gestures::{BoardClick, BoxGesture, MarkGesture};
pub use page::{
    Answer, BoardPress, Bounds, ButtonEvent, Command, Fetch, Fetched, GESTURE_KEY, GESTURE_KEYS,
    KeyEvent, MESSAGE_KEYS, Message, PRESSED_KEY, PRESSED_KEYS, Page, Part, PointerEvent, Reply,
    Timer, Verdict, WheelEvent,
};
use place::{BeforeMarks, BoardAnchor, BoardFit, Glide};
use requests::{Labels, ToolKeys};
use show::PendingShow;

use crate::loose::Loose;
use crate::view_math::{Size, no_insets, view_at};

/// A number as JavaScript writes it into a text.
fn written(value: f64) -> String {
    Number::new(value).to_string()
}

fn px(value: f64) -> String {
    format!("{}px", written(value))
}

fn json(value: &impl Serialize) -> serde_json::Value {
    serde_json::to_value(value).unwrap_or_default()
}

/// What a digest's fetch brought so far.
#[derive(Debug, Default)]
struct DigestRead {
    value: Option<VersionDigest>,
    landed: bool,
}

/// A drag that moves the canvas.
#[derive(Debug, Clone, Copy)]
struct Pan {
    pointer: i32,
    start_x: f64,
    start_y: f64,
    view_x: f64,
    view_y: f64,
    /// While view only: a press that drags nothing is a click.
    clicks: bool,
    /// In Select: the board such a press picks on.
    pick: Option<usize>,
    /// In Select: the press was off every board.
    missed: bool,
}

/// How the page draws one board by itself, for a picture of it.
#[derive(Debug, Clone, Copy, Default)]
struct Still {
    on: bool,
    /// The one board to draw. Without it, the first of them all.
    alone: Option<usize>,
    /// The show whose board is drawn.
    generation: Option<u32>,
    loaded: bool,
}

/// A saved picture that is being decoded, and the board it goes over.
struct NextPicture<Node> {
    image: Node,
    entry: Rc<MountedBoard<Node>>,
}

pub struct Viewer<P: Page> {
    page: P,
    root: P::Node,
    body: P::Node,
    canvas: P::Node,
    layer: P::Node,
    designer_dots: P::Node,
    designer_edge: P::Node,
    document: P::Node,

    base_url: Option<String>,
    token: Option<String>,
    labels: Labels,
    insets: ViewerInsets,
    still: Still,
    /// The board whose load makes the still ready. Only the show the address asked for sets it.
    still_board: Option<Rc<MountedBoard<P::Node>>>,
    /// A PDF is on screen, in place of the canvas.
    page_showing: bool,
    /// The app has said since this page loaded whether the Designer works.
    heard_designer: bool,
    /// This page draws the edge of the sign too, because the app's own is under it.
    draws_edge: bool,

    // Where the canvas stands.
    view: ViewerViewState,
    glide: Option<Glide<P::Node>>,
    reduce_motion: bool,
    fit: Option<ViewerFit>,
    /// The board that its own Fit is on for. Never on together with `fit`.
    board_fit: Option<BoardFit>,
    /// The board whose Fit button is drawn lit, by its file.
    lit_fit: Option<String>,
    /// The board fitted last, by its file. A fit can put it past the edge of the canvas, and the view may stay there
    /// once the fit has ended.
    rest_board: Option<String>,
    /// Boards that fit rest where a fit centered them.
    centered: bool,
    /// The view opens at its home, because nobody has moved it yet.
    opens: bool,
    /// Boards still say their height, so an opened view keeps opening.
    opening: bool,
    content: Size,
    restore_target: Option<ViewerViewState>,
    restore_anchor: Option<BoardAnchor>,
    before_marks: Option<BeforeMarks>,
    dots_from: (f64, f64),

    // The boards.
    mounted: Vec<Rc<MountedBoard<P::Node>>>,
    mounted_version: Option<Rc<ShownVersion<P::Node>>>,
    beside: Option<Rc<BoardFrame<P::Node>>>,
    live_board: Option<usize>,
    /// The elements of the version before, on screen until the new boards are drawn.
    leaving: Vec<P::Node>,
    leaving_version: Option<Rc<ShownVersion<P::Node>>>,
    leaving_size: Size,
    mount_generation: u32,
    drawing: Drawing<P::Node>,
    frames_loaded: bool,
    /// The boards are hidden until they are drawn.
    waiting: bool,
    picture: Option<P::Node>,
    next_picture: Option<NextPicture<P::Node>>,
    picture_request: u32,
    picture_generation: u32,
    /// A button that lost the focus because its tab moved. It gets it back once the tabs are in place.
    moved_focus: Option<P::Node>,

    // Shows.
    show_generation: u32,
    /// By number, because shows that one digest releases finish in the order they were asked for.
    shows: BTreeMap<u32, PendingShow>,
    digests: HashMap<u32, DigestRead>,
    next_digest: u32,

    // What the view hears.
    queue: Vec<ViewerEvent>,
    waiter: Option<Answer>,
    /// The view moved, and has not rested.
    view_unrested: bool,
    moving: bool,

    // Marks and input.
    marks: Vec<ViewerMark>,
    marking: bool,
    view_only: bool,
    tool: ViewerTool,
    tool_keys: ToolKeys,
    mark_gesture: Option<MarkGesture<P::Node>>,
    box_gesture: Option<BoxGesture<P::Node>>,
    board_click: Option<BoardClick>,
    live_presses: LivePresses<P::Node>,
    pick_sequence: u32,
    last_pick: Option<u32>,
    pan: Option<Pan>,
    /// Whether each of the last two presses was on a board's tab, for the double click they may make.
    tab_presses: [bool; 2],
    space_held: bool,
    board_menu_open: bool,
    tip: Option<P::Node>,
    /// The button the tip belongs to, or will once the pointer has rested on it.
    tip_for: Option<P::Node>,
}

impl<P: Page> Viewer<P> {
    /// The page before anything is shown. [`Viewer::open_address`] shows what its address asks for.
    pub fn new(page: P) -> Self {
        let token = page.query("a");
        let is_token = |token: &&String| {
            token.len() == 48
                && token
                    .bytes()
                    .all(|byte| matches!(byte, b'a'..=b'f' | b'0'..=b'9'))
        };
        let base_url = token
            .as_ref()
            .filter(is_token)
            .map(|token| page.resolve(&format!("../a/{token}/")));
        let color = |name: &str| Loose::from(page.query(name));
        let theme = color("theme");
        let colors = ["background", "dot", "muted", "border", "accent"]
            .map(|name| (name.to_owned(), color(name)));
        let mut viewer = Self {
            root: page.part(Part::Root),
            body: page.part(Part::Body),
            canvas: page.part(Part::Canvas),
            layer: page.part(Part::Layer),
            designer_dots: page.part(Part::DesignerDots),
            designer_edge: page.part(Part::DesignerEdge),
            document: page.part(Part::Document),
            base_url,
            token,
            labels: Labels::default(),
            insets: no_insets(),
            still: Still::default(),
            still_board: None,
            page_showing: false,
            heard_designer: false,
            draws_edge: false,
            view: view_at(0.0, 0.0, 1.0),
            glide: None,
            reduce_motion: page.prefers_reduced_motion(),
            fit: None,
            board_fit: None,
            lit_fit: None,
            rest_board: None,
            centered: false,
            opens: true,
            opening: false,
            content: Size::default(),
            restore_target: None,
            restore_anchor: None,
            before_marks: None,
            dots_from: (0.0, 0.0),
            mounted: Vec::new(),
            mounted_version: None,
            beside: None,
            live_board: None,
            leaving: Vec::new(),
            leaving_version: None,
            leaving_size: Size::default(),
            mount_generation: 0,
            drawing: Drawing::default(),
            frames_loaded: false,
            waiting: false,
            picture: None,
            next_picture: None,
            picture_request: 0,
            picture_generation: 0,
            moved_focus: None,
            show_generation: 0,
            shows: BTreeMap::new(),
            digests: HashMap::new(),
            next_digest: 0,
            queue: Vec::new(),
            waiter: None,
            view_unrested: false,
            moving: false,
            marks: Vec::new(),
            marking: true,
            view_only: false,
            tool: ViewerTool::Draw,
            tool_keys: ToolKeys::default(),
            mark_gesture: None,
            box_gesture: None,
            board_click: None,
            live_presses: LivePresses::default(),
            pick_sequence: 0,
            last_pick: None,
            pan: None,
            tab_presses: [false; 2],
            space_held: false,
            board_menu_open: false,
            tip: None,
            tip_for: None,
            page,
        };
        viewer.set_theme(&theme, &Loose::Record(colors.into()));
        viewer.update_marking();
        viewer
    }

    /// The browser this viewer runs in.
    pub fn page(&self) -> &P {
        &self.page
    }

    /// Runs a command that answers at once. The others go to [`Viewer::run_later`].
    pub fn run(&mut self, command: Command, first: &Loose, second: &Loose) -> Reply {
        match command {
            Command::Show | Command::Next | Command::ShowMarks | Command::SetDesignerEdge => {
                return None;
            }
            Command::GetView => return Some(json(&self.shown_view())),
            Command::SetView => {
                return Some(json(&(!self.page_showing && self.restore_view(first))));
            }
            Command::Reset => {
                self.hear_motion(first);
                return Some(json(&self.reset_view()));
            }
            Command::FitView => {
                self.hear_motion(first);
                return Some(json(&self.glide_to_fit(ViewerFit::View)));
            }
            Command::FitWidth => {
                self.hear_motion(first);
                return Some(json(&self.glide_to_fit(ViewerFit::Width)));
            }
            Command::SetInsets => self.set_insets(first),
            Command::ZoomBy => {
                let factor = first.as_finite().filter(|factor| *factor > 0.0);
                if let Some(factor) = factor.filter(|_| !self.page_showing) {
                    self.zoom_around_center(factor);
                }
            }
            Command::SetLive => self.set_live(first.as_integer().and_then(requests::index_of)),
            Command::SetTheme => self.set_theme(first, second),
            Command::SetMarking => {
                self.marking = first.as_bool() != Some(false);
                self.update_marking();
            }
            Command::SetTool => {
                if let Some(tool) = requests::known(first) {
                    self.tool = tool;
                    self.update_marking();
                }
            }
            Command::SetToolKeys => {
                if let Some(keys) = ToolKeys::take(first) {
                    self.tool_keys = keys;
                }
            }
            Command::SetViewOnly => {
                self.view_only = first.is_true();
                self.update_marking();
            }
            Command::SetDesignerWorking => self.set_designer_working(first, second),
            Command::ShowPicture => self.show_picture(first),
            Command::SetMarks => {
                self.marks = requests::take_marks(first);
                self.render_all_marks();
            }
            Command::MarkPlaces => return Some(json(&self.mark_places())),
            Command::GlideTo => {
                self.hear_motion(second);
                return Some(json(&self.glide_to(first)));
            }
            Command::ReturnFromMarks => return Some(json(&self.return_from_marks())),
        }
        None
    }

    /// Runs a command that answers with a promise.
    pub fn run_later(&mut self, command: Command, first: &Loose, answer: Answer) {
        match command {
            Command::Show => self.show(first, answer),
            Command::Next => self.next(answer),
            Command::ShowMarks => self.show_marks(answer),
            Command::SetDesignerEdge => self.set_designer_edge(first, answer),
            other => {
                let reply = self.run(other, first, &Loose::Missing);
                answer(reply.unwrap_or_default());
            }
        }
    }

    pub fn on_timer(&mut self, timer: Timer) {
        match timer {
            Timer::ViewRest => self.send_rested_view(),
            Timer::NextPoll => self.settle_waiter(Vec::new()),
            Timer::Tip => self.show_waiting_tip(),
            Timer::ViewClick => self.emit(ViewerEvent::ViewClick),
            Timer::LivePress(id) => self.live_press_unanswered(id),
            Timer::Leaving => self.boards_drawn(),
            Timer::Digests(generation) => self.finish_show(generation),
            Timer::StillHeight => self.report_still(true),
            Timer::DesignerFade => self.designer_faded_out(),
        }
    }
}
