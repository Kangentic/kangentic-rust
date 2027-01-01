//! Drags a terminal by its header onto another one, and the two change places.
//!
//! The drag writes to the elements of the windows and puts two of its own beside them. No component is drawn again
//! before it ends.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use indexmap::IndexMap;
use kangentic_shared_types::WindowCaptureRegionRect;
use kangentic_ui_common::page::{self, Listener, is_key};
use kangentic_ui_utils_text::page::TimerId;
use kangentic_ui_utils_text::terminal::terminal_layout_transition::terminal_layout_scope_of;
use kangentic_ui_window_manager::dnd::gesture_page::Pointer;
use kangentic_ui_window_manager::terminal::browser::PageElement;
use kangentic_window_api::messages::window::CaptureRegion;
use wasm_bindgen::JsCast;
use web_sys::{HtmlElement, HtmlImageElement};

use crate::command_terminal_page::CommandTerminalPage;
use crate::layer::command_terminal_layer::find;

/// How far the pointer goes before a press is a drag.
const DRAG_THRESHOLD_PX: f64 = 5.0;
pub const SWAP_FLOAT_TEST_ID: &str = "command-terminal-swap-float";
/// How long the drag waits for a picture of the terminal.
const PICTURE_WAIT_MS: f64 = 300.0;
/// What stays between the pointer and the edge of the floating piece.
const GRAB_MARGIN_PX: f64 = 48.0;
/// What the drag writes to a window.
const MOVED_PROPERTIES: [&str; 5] = ["left", "top", "width", "height", "pointer-events"];
const POSITION: usize = 4;

const FLOAT_CLASS: &str =
    "pointer-events-none absolute overflow-hidden rounded-lg border border-edge shadow-2xl";
const FLOAT_HEADER_CLASS: &str = "flex h-[54px] items-center border-b border-edge bg-surface-raised px-4 text-base font-semibold text-fg";
const LANDING_CLASS: &str = "pointer-events-none absolute hidden ring-2 ring-inset ring-accent/60";

#[derive(Debug, Clone, Copy, PartialEq)]
struct Area {
    left: f64,
    top: f64,
    width: f64,
    height: f64,
}

impl Area {
    fn has(&self, x: f64, y: f64) -> bool {
        x >= self.left && x < self.left + self.width && y >= self.top && y < self.top + self.height
    }
}

fn write(element: &HtmlElement, name: &str, value: &str) {
    // Fails only for a style that cannot be written, such as a computed one.
    let _ = element.style().set_property(name, value);
}

fn name(element: &HtmlElement, attribute: &str, value: &str) {
    // Fails only for a name that no attribute can have.
    let _ = element.set_attribute(attribute, value);
}

fn place_at(element: &HtmlElement, area: Area) {
    write(element, "left", &format!("{}px", area.left));
    write(element, "top", &format!("{}px", area.top));
    write(element, "width", &format!("{}px", area.width));
    write(element, "height", &format!("{}px", area.height));
}

/// A window where it stood when the drag began, in the overlay.
struct Tile {
    frame: HtmlElement,
    area: Area,
    /// What its own style said, for each of [`MOVED_PROPERTIES`].
    saved: [String; 5],
}

impl Tile {
    fn read(window_id: &str) -> Option<Self> {
        let frame = frame_of(window_id)?;
        let style = frame.style();
        let saved = MOVED_PROPERTIES.map(|name| style.get_property_value(name).unwrap_or_default());
        let area = Area {
            left: frame.offset_left().into(),
            top: frame.offset_top().into(),
            width: frame.offset_width().into(),
            height: frame.offset_height().into(),
        };
        Some(Self { frame, area, saved })
    }

    fn restore(&self) {
        for (name, value) in MOVED_PROPERTIES.iter().zip(&self.saved) {
            write(&self.frame, name, value);
        }
    }

    fn restore_position(&self) {
        for (name, value) in MOVED_PROPERTIES.iter().zip(&self.saved).take(POSITION) {
            write(&self.frame, name, value);
        }
    }
}

fn frame_of(window_id: &str) -> Option<HtmlElement> {
    let frame = find(&format!("[data-testid=\"window-frame-{window_id}\"]"))?;
    frame.dyn_into().ok()
}

/// The piece of the terminal that follows the pointer.
struct Float {
    element: HtmlElement,
    cut_left: f64,
    cut_top: f64,
    terminal: Area,
}

/// Where a piece of `cut` out of `full` starts, so that the pointer is in it.
fn cut_start(grab: f64, cut: f64, full: f64) -> f64 {
    (grab + GRAB_MARGIN_PX - cut).max(0.0).min(full - cut)
}

fn new_element(tag: &str) -> Option<HtmlElement> {
    page::document()?.create_element(tag).ok()?.dyn_into().ok()
}

impl Float {
    /// As small as the smallest window, so it shows how the terminal fits there.
    fn build(dragged: &Tile, tiles: &Tiles, grab: (f64, f64), background: &str) -> Option<Self> {
        let areas = || tiles.values().map(|tile| tile.area);
        let width = areas().fold(dragged.area.width, |width, area| width.min(area.width));
        let height = areas().fold(dragged.area.height, |height, area| height.min(area.height));
        let cut_left = cut_start(grab.0, width, dragged.area.width);
        let cut_top = cut_start(grab.1, height, dragged.area.height);
        let element = new_element("div")?;
        element.set_class_name(FLOAT_CLASS);
        place_at(
            &element,
            Area {
                left: dragged.area.left + cut_left,
                top: dragged.area.top + cut_top,
                width,
                height,
            },
        );
        write(&element, "background-color", background);
        write(&element, "opacity", "0.9");
        write(&element, "z-index", "1000");
        name(&element, "data-testid", SWAP_FLOAT_TEST_ID);
        name(&element, "aria-hidden", "true");
        let label = dragged
            .frame
            .query_selector("[data-testid=\"command-bar-label\"]");
        let title = label
            .ok()
            .flatten()
            .and_then(|label| label.text_content())
            .unwrap_or_default();
        let header = new_element("div")?;
        header.set_class_name(FLOAT_HEADER_CLASS);
        header.set_text_content(Some(&title));
        // Fails only for an element that would be in itself.
        let _ = element.append_child(&header);
        Some(Self {
            element,
            cut_left,
            cut_top,
            terminal: dragged.area,
        })
    }

    /// Shows the picture in place of the plain header.
    fn paint(&self, picture: &str) {
        let image = new_element("img").and_then(|image| image.dyn_into::<HtmlImageElement>().ok());
        let Some(image) = image else {
            return;
        };
        image.set_src(picture);
        image.set_alt("");
        image.set_draggable(false);
        image.set_class_name("absolute max-w-none");
        place_at(
            &image,
            Area {
                // The border of the piece is one pixel wide.
                left: -self.cut_left - 1.0,
                top: -self.cut_top - 1.0,
                ..self.terminal
            },
        );
        name(&image, "data-testid", "command-terminal-swap-picture");
        self.element.replace_children_with_node_1(&image);
    }
}

fn build_landing_mark(background: &str) -> Option<HtmlElement> {
    let mark = new_element("div")?;
    mark.set_class_name(LANDING_CLASS);
    write(&mark, "background-color", background);
    write(&mark, "z-index", "999");
    name(&mark, "data-testid", "command-terminal-swap-landing");
    name(&mark, "aria-hidden", "true");
    Some(mark)
}

fn show(element: &HtmlElement, is_shown: bool) {
    let classes = element.class_list();
    // Fails only for a name that is no class.
    let _ = if is_shown {
        classes.remove_1("hidden")
    } else {
        classes.add_1("hidden")
    };
}

type Tiles = IndexMap<String, Tile>;

/// What a drag has from its first move on.
struct Moving {
    tiles: Tiles,
    /// Where the overlay is in the window.
    origin: (f64, f64),
    float: Float,
    landing_mark: HtmlElement,
}

/// What came of the picture of the terminal.
enum Picture {
    Waiting,
    /// `None` when there is none.
    Taken(Option<String>),
}

/// Hears the dragged window and the one it was dropped on.
pub type SwapWindows = Rc<dyn Fn(&str, &str)>;

pub struct SwapDragOptions {
    /// The window that is dragged.
    pub window_id: String,
    /// The windows of the layout.
    pub window_ids: Vec<String>,
    pub swap: SwapWindows,
    pub terminal_background: String,
}

struct SwapDrag {
    page: CommandTerminalPage,
    options: SwapDragOptions,
    start: Pointer,
    moving: RefCell<Option<Rc<Moving>>>,
    /// The window whose place is shown as the landing.
    target_id: RefCell<Option<String>>,
    /// The window under the pointer. It is the target once the picture is taken.
    pointed_id: RefCell<Option<String>>,
    picture: RefCell<Picture>,
    picture_timer: Cell<Option<TimerId>>,
    is_finished: Cell<bool>,
    listeners: RefCell<Vec<Listener>>,
}

impl SwapDrag {
    /// Takes the picture before anything moves.
    fn take_picture(self: &Rc<Self>) {
        let Some(frame) = frame_of(&self.options.window_id) else {
            self.picture.replace(Picture::Taken(None));
            return;
        };
        let place = frame.get_bounding_client_rect();
        let late = Rc::clone(self);
        let timer = self
            .page
            .windows
            .timers
            .set_timeout(PICTURE_WAIT_MS, Box::new(move || late.have_picture(None)));
        self.picture_timer.set(Some(timer));
        let captured = self.page.ask(CaptureRegion {
            rect: WindowCaptureRegionRect {
                x: place.x().into(),
                y: place.y().into(),
                width: place.width().into(),
                height: place.height().into(),
            },
        });
        let drag = Rc::clone(self);
        drop(self.page.start(async move {
            drag.have_picture(captured.await.ok().flatten());
        }));
    }

    /// Only the first answer counts.
    fn have_picture(&self, picture: Option<String>) {
        if matches!(*self.picture.borrow(), Picture::Taken(_)) {
            return;
        }
        if let Some(timer) = self.picture_timer.take() {
            self.page.windows.timers.clear_timeout(timer);
        }
        let picture = picture.filter(|picture| !picture.is_empty());
        self.picture.replace(Picture::Taken(picture.clone()));
        if self.is_finished.get() {
            return;
        }
        if let (Some(moving), Some(picture)) = (self.moving(), picture) {
            moving.float.paint(&picture);
        }
        let pointed_id = self.pointed_id.borrow().clone();
        self.show_target(pointed_id);
    }

    fn moving(&self) -> Option<Rc<Moving>> {
        self.moving.borrow().clone()
    }

    /// Reads where every window stands, and puts the floating piece over them.
    fn activate(&self) -> Option<Rc<Moving>> {
        let ids = self.options.window_ids.iter();
        let tiles: Tiles = ids
            .filter_map(|id| Some((id.clone(), Tile::read(id)?)))
            .collect();
        let dragged = tiles.get(&self.options.window_id)?;
        let overlay = dragged.frame.parent_element()?;
        if tiles.len() < 2 {
            return None;
        }
        let place = overlay.get_bounding_client_rect();
        let origin = (place.left(), place.top());
        let grab = (
            self.start.x - origin.0 - dragged.area.left,
            self.start.y - origin.1 - dragged.area.top,
        );
        let background = &self.options.terminal_background;
        let float = Float::build(dragged, &tiles, grab, background)?;
        let landing_mark = build_landing_mark(background)?;
        for tile in tiles.values() {
            write(&tile.frame, "pointer-events", "none");
        }
        if let Picture::Taken(Some(picture)) = &*self.picture.borrow() {
            float.paint(picture);
        }
        // Fails only for an element that would be in itself.
        let _ = overlay.append_with_node_2(&landing_mark, &float.element);
        let moving = Rc::new(Moving {
            tiles,
            origin,
            float,
            landing_mark,
        });
        self.moving.replace(Some(Rc::clone(&moving)));
        Some(moving)
    }

    /// Has the terminals take the size of their windows.
    fn refit(&self, frame: &HtmlElement) {
        let resizes = self.page.windows.resizes.clone();
        self.change_layout(frame, move || resizes.schedule());
    }

    fn change_layout(&self, frame: &HtmlElement, change: impl FnOnce()) {
        let element = PageElement(frame.clone().into());
        let scope = terminal_layout_scope_of(Some(&element));
        self.page
            .windows
            .layouts
            .run_layout_change(scope.as_ref(), change);
    }

    /// Shows the two windows as they would be after the drop.
    fn show_target(&self, next_id: Option<String>) {
        let Some(moving) = self.moving() else {
            return;
        };
        let is_waiting = matches!(*self.picture.borrow(), Picture::Waiting);
        if is_waiting || next_id == *self.target_id.borrow() {
            return;
        }
        let Some(dragged) = moving.tiles.get(&self.options.window_id) else {
            return;
        };
        let previous_id = self.target_id.replace(next_id.clone());
        let tile = |id: Option<String>| id.and_then(|id| moving.tiles.get(&id));
        let (previous, next) = (tile(previous_id), tile(next_id));
        if let Some(previous) = previous {
            previous.restore_position();
        }
        if let Some(next) = next {
            place_at(&dragged.frame, next.area);
            place_at(&next.frame, dragged.area);
            place_at(&moving.landing_mark, next.area);
            show(&moving.landing_mark, true);
        } else {
            show(&moving.landing_mark, false);
            if previous.is_some() {
                dragged.restore_position();
            }
        }
        // All of them are in one scope.
        if let Some(moved) = previous.or(next) {
            self.refit(&moved.frame);
        }
    }

    fn on_move(&self, pointer: Pointer) {
        let (moved_x, moved_y) = (pointer.x - self.start.x, pointer.y - self.start.y);
        let moving = if let Some(moving) = self.moving() {
            moving
        } else {
            if moved_x.hypot(moved_y) < DRAG_THRESHOLD_PX {
                return;
            }
            let Some(moving) = self.activate() else {
                self.finish(false);
                return;
            };
            moving
        };
        write(
            &moving.float.element,
            "transform",
            &format!("translate3d({moved_x}px, {moved_y}px, 0)"),
        );
        let (x, y) = (pointer.x - moving.origin.0, pointer.y - moving.origin.1);
        let mut others = moving
            .tiles
            .iter()
            .filter(|(id, _)| **id != self.options.window_id);
        let hit = others
            .find(|(_, tile)| tile.area.has(x, y))
            .map(|(id, _)| id.clone());
        self.pointed_id.replace(hit.clone());
        self.show_target(hit);
    }

    /// Ends the drag. With `commit` the windows change places when the pointer is over another one.
    fn finish(&self, commit: bool) {
        if self.is_finished.replace(true) {
            return;
        }
        let (moving, target_id) = (self.moving.take(), self.target_id.take());
        let listeners = self.listeners.take();
        drop(listeners);
        let Some(moving) = moving else {
            return;
        };
        for tile in moving.tiles.values() {
            tile.restore();
        }
        moving.landing_mark.remove();
        moving.float.element.remove();
        let Some(dragged) = moving.tiles.get(&self.options.window_id) else {
            return;
        };
        let landed_on = self.pointed_id.borrow().clone().filter(|_| commit);
        if let Some(landed_on) = landed_on {
            self.change_layout(&dragged.frame, || {
                (self.options.swap)(&self.options.window_id, &landed_on);
            });
        } else if target_id.is_some_and(|id| moving.tiles.contains_key(&id)) {
            self.refit(&dragged.frame);
        }
    }

    /// Hears the pointer everywhere, and the ways a drag is given up.
    fn listen(self: &Rc<Self>) {
        let (Some(window), Some(document)) = (page::window(), page::document()) else {
            return;
        };
        let on = |call: fn(&Self, Pointer)| {
            let drag = Rc::clone(self);
            move |event: web_sys::Event| {
                // The handler may be dropped while it runs.
                let drag = Rc::clone(&drag);
                if let Some(pointer) =
                    Pointer::of(&event).filter(|pointer| pointer.id == drag.start.id)
                {
                    call(&drag, pointer);
                }
            }
        };
        let (blurred, pressed) = (Rc::clone(self), Rc::clone(self));
        self.listeners.replace(vec![
            Listener::bubble(&window, "pointermove", on(Self::on_move)),
            Listener::bubble(&window, "pointerup", on(|drag, _| drag.finish(true))),
            Listener::bubble(&window, "pointercancel", on(|drag, _| drag.finish(false))),
            Listener::bubble(&window, "blur", move |_| Rc::clone(&blurred).finish(false)),
            Listener::capture(&document, "keydown", move |event| {
                let drag = Rc::clone(&pressed);
                if is_key(&event, "Escape") && drag.moving().is_some() {
                    event.stop_immediate_propagation();
                    drag.finish(false);
                }
            }),
        ]);
    }
}

/// Starts with a press on the header of a terminal. It does nothing while there is no other terminal.
pub fn start_command_terminal_swap_drag(
    page: &CommandTerminalPage,
    pointer: Pointer,
    options: SwapDragOptions,
) {
    if pointer.button != 0 || options.window_ids.len() < 2 {
        return;
    }
    let drag = Rc::new(SwapDrag {
        page: page.clone(),
        options,
        start: pointer,
        moving: RefCell::default(),
        target_id: RefCell::default(),
        pointed_id: RefCell::default(),
        picture: RefCell::new(Picture::Waiting),
        picture_timer: Cell::default(),
        is_finished: Cell::default(),
        listeners: RefCell::default(),
    });
    drag.take_picture();
    drag.listen();
}
