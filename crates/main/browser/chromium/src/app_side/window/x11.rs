//! Panes' windows on Linux, under X11 or XWayland. Chromium's own window sits inside, and belongs to the helper.
//!
//! These calls go over a connection of their own, beside the one of GTK. A window of one connection can be the
//! child of a window of another.

mod frames;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::thread;

use kangentic_browser_pane::{PaneError, Rect, WindowHandle};
use x11rb::connection::{Connection, RequestConnection};
use x11rb::errors::{ReplyError, ReplyOrIdError};
use x11rb::protocol::Event;
use x11rb::protocol::shape::{self, SK, SO};
use x11rb::protocol::xproto::{
    ClipOrdering, ConfigureWindowAux, ConnectionExt, CreateWindowAux, EventMask, InputFocus,
    Rectangle, Screen, StackMode, Window, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::{CURRENT_TIME, NONE};

use self::frames::Frames;
use super::super::desk::lock;
use super::{Host, HostWindows, parts_around};

type Gone = Box<dyn FnOnce() + Send>;

struct Display {
    connection: Arc<RustConnection>,
    /// Who hears that a window is gone, also when it went with the window around it.
    gone: Arc<Mutex<HashMap<Window, Gone>>>,
    screen: Screen,
    frames: Arc<Frames>,
    /// The window around every pane that is not in one of the app's. It is never shown.
    parked: Cell<Option<Window>>,
}

thread_local! {
    static DISPLAY: RefCell<Option<Rc<Display>>> = const { RefCell::new(None) };
}

fn system_error(error: &dyn std::error::Error) -> PaneError {
    PaneError::System {
        code: 0,
        message: error.to_string(),
    }
}

fn refused(error: ReplyError) -> PaneError {
    match error {
        ReplyError::X11Error(error) if error.error_kind == x11rb::protocol::ErrorKind::Window => {
            PaneError::BadWindow
        }
        error => system_error(&error),
    }
}

fn no_answer(error: x11rb::errors::ConnectionError) -> PaneError {
    refused(error.into())
}

fn display() -> Result<Rc<Display>, PaneError> {
    if let Some(display) = DISPLAY.with(|display| display.borrow().clone()) {
        return Ok(display);
    }
    let (connection, number) = x11rb::connect(None).map_err(|error| system_error(&error))?;
    let screen = connection
        .setup()
        .roots
        .get(number)
        .cloned()
        .ok_or(PaneError::Unavailable)?;
    let known = connection
        .extension_information(shape::X11_EXTENSION_NAME)
        .map_err(no_answer)?;
    if known.is_none() {
        return Err(PaneError::Unavailable);
    }
    let connection = Arc::new(connection);
    let gone: Arc<Mutex<HashMap<Window, Gone>>> = Arc::default();
    let frames = Arc::new(Frames::new(Arc::clone(&connection), number)?);
    let (events, listeners) = (Arc::clone(&connection), Arc::clone(&gone));
    let of_events = Arc::clone(&frames);
    thread::spawn(move || {
        while let Ok(event) = events.wait_for_event() {
            of_events.hear(&event);
            if let Event::DestroyNotify(event) = event {
                let gone = lock(&listeners).remove(&event.window);
                if let Some(gone) = gone {
                    gone();
                }
            }
        }
    });
    let display = Rc::new(Display {
        connection,
        gone,
        screen,
        frames,
        parked: Cell::new(None),
    });
    DISPLAY.with(|known| *known.borrow_mut() = Some(Rc::clone(&display)));
    Ok(display)
}

fn window_of(handle: isize) -> Result<Window, PaneError> {
    Window::try_from(handle)
        .ok()
        .filter(|window| *window != NONE)
        .ok_or(PaneError::BadWindow)
}

/// X11 counts places in 16 bits, and knows no window without a size.
fn place(value: i32) -> i16 {
    i16::try_from(value).unwrap_or(if value < 0 { i16::MIN } else { i16::MAX })
}

fn length(value: i32) -> u16 {
    u16::try_from(value.max(1)).unwrap_or(u16::MAX)
}

fn area(area: &Rect) -> Rectangle {
    Rectangle {
        x: place(area.x),
        y: place(area.y),
        width: length(area.width),
        height: length(area.height),
    }
}

/// One without a size lies where its window has nothing to show.
fn corner(bounds: Rect) -> (i16, i16) {
    if bounds.is_empty() {
        (i16::MIN, i16::MIN)
    } else {
        (place(bounds.x), place(bounds.y))
    }
}

impl Display {
    fn make(&self, parent: Window, bounds: Rect) -> Result<Window, PaneError> {
        let window = self
            .connection
            .generate_id()
            .map_err(|error: ReplyOrIdError| system_error(&error))?;
        let (x, y) = corner(bounds);
        // The look of the screen, and not the one of the app's window: GTK picks its own, and X11 refuses Chromium's
        // window inside one of another look.
        let made = self.connection.create_window(
            self.screen.root_depth,
            window,
            parent,
            x,
            y,
            length(bounds.width),
            length(bounds.height),
            0,
            WindowClass::INPUT_OUTPUT,
            self.screen.root_visual,
            // No window manager gets to see it.
            &CreateWindowAux::new()
                .background_pixel(self.screen.white_pixel)
                .border_pixel(0)
                .colormap(self.screen.default_colormap)
                .event_mask(EventMask::STRUCTURE_NOTIFY)
                .override_redirect(1),
        );
        made.map_err(no_answer)?.check().map_err(refused)?;
        Ok(window)
    }

    fn parked(&self) -> Result<Window, PaneError> {
        if let Some(parked) = self.parked.get() {
            return Ok(parked);
        }
        let parked = self.make(self.screen.root, Rect::new(0, 0, 1, 1))?;
        self.parked.set(Some(parked));
        Ok(parked)
    }

    fn change(&self, host: Host, change: &ConfigureWindowAux) -> Result<(), PaneError> {
        let window = window_of(host.0)?;
        let changed = self
            .connection
            .configure_window(window, change)
            .map_err(no_answer)?;
        changed.check().map_err(refused)
    }

    fn parent(&self, window: Window) -> Option<Window> {
        let tree = self.connection.query_tree(window).ok()?.reply().ok()?;
        (tree.parent != NONE).then_some(tree.parent)
    }

    /// Give the keyboard to the window around a pane when the pane has it. X11 would give it to whichever window
    /// the page named, or to nobody.
    fn release_keyboard(&self, window: Window) -> Option<()> {
        let mut holder = self.connection.get_input_focus().ok()?.reply().ok()?.focus;
        while holder != window {
            // 0 and 1 stand for nobody and for whichever window has the mouse.
            holder = (holder > 1).then(|| self.parent(holder)).flatten()?;
        }
        let parent = self.parent(window)?;
        let given = self
            .connection
            .set_input_focus(InputFocus::PARENT, parent, CURRENT_TIME);
        given.ok()?.check().ok()
    }
}

pub(super) struct X11Windows;

impl HostWindows for X11Windows {
    fn create(
        &self,
        parent: Option<WindowHandle>,
        bounds: Rect,
        gone: Box<dyn FnOnce() + Send>,
    ) -> Result<Host, PaneError> {
        let display = display()?;
        let parent = match parent {
            Some(parent) => window_of(parent.0)?,
            None => display.parked()?,
        };
        let window = display.make(parent, bounds)?;
        lock(&display.gone).insert(window, gone);
        Ok(Host(
            isize::try_from(window).map_err(|error| system_error(&error))?,
        ))
    }

    fn destroy(&self, host: Host) {
        let (Ok(display), Ok(window)) = (display(), window_of(host.0)) else {
            return;
        };
        display.frames.remove(window);
        if let Ok(destroyed) = display.connection.destroy_window(window) {
            // One that is already gone is an error that needs nothing done.
            let _ = destroyed.check();
        }
    }

    fn place(&self, host: Host, bounds: Rect) -> Result<(), PaneError> {
        let (x, y) = corner(bounds);
        let change = ConfigureWindowAux::new()
            .x(i32::from(x))
            .y(i32::from(y))
            .width(u32::from(length(bounds.width)))
            .height(u32::from(length(bounds.height)));
        let display = display()?;
        display.change(host, &change)?;
        display.frames.fit(window_of(host.0)?, bounds)
    }

    fn raise(&self, host: Host) -> Result<(), PaneError> {
        let display = display()?;
        display.change(
            host,
            &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE),
        )?;
        display.frames.stay_in_front();
        Ok(())
    }

    fn frame(
        &self,
        host: Host,
        bounds: Rect,
        areas: &[(bool, Rect)],
        scale: f64,
    ) -> Result<(), PaneError> {
        let display = display()?;
        display
            .frames
            .set_areas(window_of(host.0)?, bounds, areas, scale)
    }

    fn show(&self, host: Host, is_shown: bool) {
        let (Ok(display), Ok(window)) = (display(), window_of(host.0)) else {
            return;
        };
        let shown = if is_shown {
            display.connection.map_window(window)
        } else {
            display.release_keyboard(window);
            display.connection.unmap_window(window)
        };
        if let Ok(shown) = shown {
            // One that is gone already needs nothing done.
            let _ = shown.check();
        }
    }

    fn take_input(&self, host: Host, takes: bool) -> Result<(), PaneError> {
        let (display, window) = (display()?, window_of(host.0)?);
        let connection = &*display.connection;
        // What the window shows is another shape, which stays. The windows inside this one get no mouse either.
        let asked = if takes {
            shape::mask(connection, SO::SET, SK::INPUT, window, 0, 0, NONE)
        } else {
            let (how, order) = (SO::SET, ClipOrdering::UNSORTED);
            shape::rectangles(connection, how, SK::INPUT, order, window, 0, 0, &[])
        };
        asked.map_err(no_answer)?.check().map_err(refused)
    }

    fn set_parent(&self, host: Host, parent: WindowHandle) -> Result<(), PaneError> {
        let (display, window, parent) = (display()?, window_of(host.0)?, window_of(parent.0)?);
        let moved = display
            .connection
            .reparent_window(window, parent, 0, 0)
            .map_err(no_answer)?;
        moved.check().map_err(refused)
    }

    fn cut(&self, host: Host, bounds: Rect, holes: &[Rect]) -> Result<(), PaneError> {
        let (display, window) = (display()?, window_of(host.0)?);
        let connection = &display.connection;
        if holes.is_empty() {
            let whole = shape::mask(&**connection, SO::SET, SK::BOUNDING, window, 0, 0, NONE);
            return whole.map_err(no_answer)?.check().map_err(refused);
        }
        // In one step. The page would show over the app's menu between two. What is outside the shape gets no mouse
        // either.
        let parts: Vec<_> = parts_around(bounds, holes).iter().map(area).collect();
        let (how, order) = (SO::SET, ClipOrdering::UNSORTED);
        let cut = shape::rectangles(
            &**connection,
            how,
            SK::BOUNDING,
            order,
            window,
            0,
            0,
            &parts,
        );
        cut.map_err(no_answer)?.check().map_err(refused)
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;

    const OWN_SCREEN: &str = "KANGENTIC_TEST_OWN_SCREEN";

    /// The window the mouse is in, of those right inside `parent`.
    fn under_the_mouse(display: &Display, parent: Window) -> Window {
        let asked = display.connection.query_pointer(parent).unwrap();
        asked.reply().unwrap().child
    }

    #[test]
    #[ignore = "needs the VM"]
    fn a_pane_that_takes_no_input_leaves_the_mouse_to_the_window_around_it() {
        if std::env::var_os(OWN_SCREEN).is_none() {
            let test = "app_side::window::x11::tests::a_pane_that_takes_no_input_leaves_the_mouse_to_the_window_around_it";
            let ran = Command::new("xvfb-run")
                .arg("-a")
                .arg(std::env::current_exe().unwrap())
                .args([test, "--exact", "--ignored", "--nocapture"])
                .env(OWN_SCREEN, "1")
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&ran.stdout);
            let why = String::from_utf8_lossy(&ran.stderr);
            assert!(
                ran.status.success() && said.contains("1 passed"),
                "{said}{why}"
            );
            return;
        }
        let display = display().unwrap();
        let app = display
            .make(display.screen.root, Rect::new(0, 0, 300, 200))
            .unwrap();
        let shown = display.connection.map_window(app).unwrap();
        shown.check().unwrap();
        let bounds = Rect::new(100, 50, 100, 100);
        let around = WindowHandle(isize::try_from(app).unwrap());
        let pane = X11Windows
            .create(Some(around), bounds, Box::new(|| {}))
            .unwrap();
        X11Windows.show(pane, true);
        let moved =
            display
                .connection
                .warp_pointer(NONE, display.screen.root, 0, 0, 0, 0, 150, 100);
        moved.unwrap().check().unwrap();

        let window = window_of(pane.0).unwrap();
        assert_eq!(under_the_mouse(&display, app), window);
        X11Windows.take_input(pane, false).unwrap();
        assert_eq!(under_the_mouse(&display, app), NONE);
        // A menu that opens and closes meanwhile changes only what is seen.
        let menu = Rect::new(0, 0, 20, 20);
        X11Windows.cut(pane, bounds, &[menu]).unwrap();
        X11Windows.cut(pane, bounds, &[]).unwrap();
        assert_eq!(under_the_mouse(&display, app), NONE);
        X11Windows.take_input(pane, true).unwrap();
        assert_eq!(under_the_mouse(&display, app), window);
    }
}
