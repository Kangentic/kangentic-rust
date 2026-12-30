//! The frames of the app's own windows. A window manager draws none there, because the page draws the title bar.
//!
//! Over the page lies a window that nobody can see, shaped like the edges and the title bar. So the mouse never reaches
//! the page there, as in Electron, and a press belongs to this program, which alone can hand it to the window manager.
//! Chromium's own window would keep it, and no other program can take it away.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use kangentic_browser_pane::{PaneError, Rect};
use x11rb::connection::Connection as _;
use x11rb::errors::ReplyOrIdError;
use x11rb::protocol::Event;
use x11rb::protocol::shape::{self, SK, SO};
use x11rb::protocol::xproto::{
    AtomEnum, ButtonPressEvent, ChangeWindowAttributesAux, ClientMessageEvent, ClipOrdering,
    ConfigureWindowAux, ConnectionExt, CreateWindowAux, Cursor, EventMask, KeyButMask,
    MotionNotifyEvent, StackMode, Window, WindowClass,
};
use x11rb::resource_manager::new_from_default;
use x11rb::rust_connection::RustConnection;
use x11rb::{COPY_FROM_PARENT, cursor};

use super::super::super::desk::lock;
use super::super::frame::{Edge, Parts, Press};
use super::{length, no_answer, refused, system_error};

x11rb::atom_manager! {
    Names: NamesCookie {
        _NET_WM_MOVERESIZE,
        _NET_WM_STATE,
        _NET_WM_STATE_FULLSCREEN,
        _NET_WM_STATE_MAXIMIZED_HORZ,
        _NET_WM_STATE_MAXIMIZED_VERT,
    }
}

/// How the window manager counts a move, beside the eight edges.
const MOVE: u32 = 8;
/// The first button of the mouse, and that a program asks and not a pager.
const FIRST: u8 = 1;
const FROM_PROGRAM: u32 = 1;
/// Turns a state on or off, whichever it is not.
const TOGGLE: u32 = 2;

struct Frame {
    window: Window,
    /// The app's window around the page.
    around: Window,
    parts: Parts,
    /// A press on the title bar, until the mouse moves or the button is up.
    pressed: Option<Press>,
    /// The first of two clicks.
    clicked: Option<Press>,
    /// Where the pointer has the look of a resize.
    looks: Option<Edge>,
}

pub(super) struct Frames {
    connection: Arc<RustConnection>,
    root: Window,
    names: Names,
    pointers: Vec<(Edge, Cursor)>,
    /// By the window of the page.
    all: Mutex<HashMap<Window, Frame>>,
}

impl Frames {
    pub(super) fn new(connection: Arc<RustConnection>, screen: usize) -> Result<Self, PaneError> {
        let root = connection.setup().roots.get(screen).map(|one| one.root);
        let names = Names::new(&*connection).map_err(no_answer)?;
        let known = new_from_default(&*connection).map_err(|error| system_error(&error))?;
        let looks = cursor::Handle::new(&*connection, screen, &known).map_err(no_answer)?;
        let looks = looks.reply().map_err(|error| system_error(&error))?;
        let pointers = Edge::ALL.map(|edge| {
            let pointer = looks.load_cursor(&*connection, edge.pointer());
            pointer.map(|pointer| (edge, pointer))
        });
        let pointers = pointers.into_iter().collect::<Result<_, ReplyOrIdError>>();
        Ok(Self {
            root: root.ok_or(PaneError::Unavailable)?,
            names: names.reply().map_err(refused)?,
            pointers: pointers.map_err(|error| system_error(&error))?,
            all: Mutex::default(),
            connection,
        })
    }

    /// Lays a frame over a page, or changes the areas of the one it has.
    pub(super) fn set_areas(
        &self,
        page: Window,
        bounds: Rect,
        areas: &[(bool, Rect)],
        scale: f64,
    ) -> Result<(), PaneError> {
        let mut all = lock(&self.all);
        if let Some(frame) = all.get_mut(&page) {
            frame.parts.set_areas(areas, scale);
            return self.shape(frame);
        }
        let tree = self.connection.query_tree(page).map_err(no_answer)?;
        let around = tree.reply().map_err(refused)?.parent;
        let window = self
            .connection
            .generate_id()
            .map_err(|error: ReplyOrIdError| system_error(&error))?;
        let hears = EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION;
        let made = self.connection.create_window(
            0,
            window,
            around,
            0,
            0,
            length(bounds.width),
            length(bounds.height),
            0,
            WindowClass::INPUT_ONLY,
            COPY_FROM_PARENT,
            &CreateWindowAux::new()
                .event_mask(hears)
                .override_redirect(1),
        );
        made.map_err(no_answer)?.check().map_err(refused)?;
        let mut frame = Frame {
            window,
            around,
            parts: Parts::new((bounds.width, bounds.height)),
            pressed: None,
            clicked: None,
            looks: None,
        };
        frame.parts.set_areas(areas, scale);
        // Asked to be told first, so that no change is missed between the two.
        let states = ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE);
        let heard = self
            .connection
            .change_window_attributes(around, &states)
            .map_err(no_answer)?;
        heard.check().map_err(refused)?;
        frame.parts.is_large = self.is_large(around);
        self.shape(&frame)?;
        let shown = self.connection.map_window(window).map_err(no_answer)?;
        shown.check().map_err(refused)?;
        all.insert(page, frame);
        Ok(())
    }

    /// The page has another size, and so has its window.
    pub(super) fn fit(&self, page: Window, bounds: Rect) -> Result<(), PaneError> {
        let mut all = lock(&self.all);
        let Some(frame) = all.get_mut(&page) else {
            return Ok(());
        };
        frame.parts.size = (bounds.width, bounds.height);
        let size = ConfigureWindowAux::new()
            .width(u32::from(length(bounds.width)))
            .height(u32::from(length(bounds.height)));
        let sized = self.connection.configure_window(frame.window, &size);
        sized.map_err(no_answer)?.check().map_err(refused)?;
        self.shape(frame)
    }

    /// Something else in one of the windows came to the front.
    pub(super) fn stay_in_front(&self) {
        let above = ConfigureWindowAux::new().stack_mode(StackMode::ABOVE);
        for frame in lock(&self.all).values() {
            if let Ok(raised) = self.connection.configure_window(frame.window, &above) {
                // One that is gone already needs nothing done.
                let _ = raised.check();
            }
        }
    }

    /// The page goes. Its window may be gone already, and the frame with it.
    pub(super) fn remove(&self, page: Window) {
        let frame = lock(&self.all).remove(&page);
        if let Some(frame) = frame
            && let Ok(destroyed) = self.connection.destroy_window(frame.window)
        {
            // It went with the window around it.
            let _ = destroyed.check();
        }
    }

    fn shape(&self, frame: &Frame) -> Result<(), PaneError> {
        let areas = frame.parts.areas();
        let areas: Vec<_> = areas.iter().map(super::area).collect();
        let shaped = shape::rectangles(
            &*self.connection,
            SO::SET,
            SK::BOUNDING,
            ClipOrdering::UNSORTED,
            frame.window,
            0,
            0,
            &areas,
        );
        shaped.map_err(no_answer)?.check().map_err(refused)
    }

    /// Whether the window fills the screen or all of the free part of it.
    fn is_large(&self, around: Window) -> bool {
        let states = self.connection.get_property(
            false,
            around,
            self.names._NET_WM_STATE,
            AtomEnum::ATOM,
            0,
            64,
        );
        let states = states.ok().and_then(|states| states.reply().ok());
        let states: Vec<_> = states
            .iter()
            .filter_map(|states| states.value32())
            .flatten()
            .collect();
        let is = |state| states.contains(&state);
        is(self.names._NET_WM_STATE_FULLSCREEN)
            || is(self.names._NET_WM_STATE_MAXIMIZED_HORZ)
                && is(self.names._NET_WM_STATE_MAXIMIZED_VERT)
    }

    /// On the thread that reads what the display says.
    pub(super) fn hear(&self, event: &Event) {
        match event {
            Event::ButtonPress(press) if press.detail == FIRST => self.pressed(press),
            Event::ButtonRelease(release) if release.detail == FIRST => {
                self.with(release.event, |frame| frame.pressed = None);
            }
            Event::MotionNotify(step) => self.moved(step),
            Event::PropertyNotify(change) if change.atom == self.names._NET_WM_STATE => {
                let is_large = self.is_large(change.window);
                for frame in lock(&self.all).values_mut() {
                    if frame.around == change.window && frame.parts.is_large != is_large {
                        frame.parts.is_large = is_large;
                        if let Err(error) = self.shape(frame) {
                            eprintln!("kangentic-chromium-pane: a window keeps its edges: {error}");
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn with<T>(&self, window: Window, work: impl FnOnce(&mut Frame) -> T) -> Option<T> {
        let mut all = lock(&self.all);
        all.values_mut()
            .find(|frame| frame.window == window)
            .map(work)
    }

    fn pressed(&self, event: &ButtonPressEvent) {
        let press = Press {
            time: event.time,
            at: (event.root_x.into(), event.root_y.into()),
        };
        self.with(event.event, |frame| {
            let at = (event.event_x.into(), event.event_y.into());
            if let Some(edge) = frame.parts.edge_at(at) {
                frame.clicked = None;
                return self.hand_over(frame.around, press, edge as u32);
            }
            let first = frame.clicked.take();
            if first.is_some_and(|first| press.is_second_of(first)) {
                let states = [
                    TOGGLE,
                    self.names._NET_WM_STATE_MAXIMIZED_VERT,
                    self.names._NET_WM_STATE_MAXIMIZED_HORZ,
                    FROM_PROGRAM,
                    0,
                ];
                self.tell_manager(frame.around, self.names._NET_WM_STATE, states);
                return;
            }
            frame.clicked = Some(press);
            // The window manager takes the mouse when it moves a window, and a second click would never come here. So it
            // gets it with the first step.
            frame.pressed = Some(press);
        });
    }

    fn moved(&self, event: &MotionNotifyEvent) {
        let now = (event.root_x.into(), event.root_y.into());
        self.with(event.event, |frame| {
            if !event.state.contains(KeyButMask::BUTTON1) {
                frame.pressed = None;
                let at = (event.event_x.into(), event.event_y.into());
                return self.look(frame, frame.parts.edge_at(at));
            }
            if let Some(press) = frame.pressed.take_if(|press| press.at != now) {
                // From where the press was, so nothing is lost of the way.
                self.hand_over(frame.around, press, MOVE);
            }
        });
    }

    /// The window manager goes on with the mouse from here.
    fn hand_over(&self, around: Window, press: Press, how: u32) {
        // It cannot take the mouse from a program that holds it, and a press holds it.
        if let Ok(let_go) = self.connection.ungrab_pointer(press.time) {
            // It fails when nobody holds the mouse, and then the window manager can take it.
            let _ = let_go.check();
        }
        let (x, y) = (press.at.0.cast_unsigned(), press.at.1.cast_unsigned());
        let what = [x, y, how, FIRST.into(), FROM_PROGRAM];
        self.tell_manager(around, self.names._NET_WM_MOVERESIZE, what);
    }

    fn tell_manager(&self, around: Window, kind: u32, what: [u32; 5]) {
        let message = ClientMessageEvent::new(32, around, kind, what);
        let hears = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        if let Ok(sent) = self.connection.send_event(false, self.root, hears, message) {
            // Without a window manager nobody does it.
            let _ = sent.check();
        }
    }

    fn look(&self, frame: &mut Frame, edge: Option<Edge>) {
        if frame.looks == edge {
            return;
        }
        frame.looks = edge;
        let pointer = self.pointers.iter().find(|(of, _)| Some(*of) == edge);
        // None is the one of the window around it.
        let pointer = pointer.map_or(x11rb::NONE, |(_, pointer)| *pointer);
        let look = ChangeWindowAttributesAux::new().cursor(pointer);
        if let Ok(changed) = self
            .connection
            .change_window_attributes(frame.window, &look)
        {
            // It fails for a frame that is gone, and no mouse is over that one.
            let _ = changed.check();
        }
    }
}
