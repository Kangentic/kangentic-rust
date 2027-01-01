//! The panel over the board: its header, the rail, and the area its terminals are tiled in.
//!
//! A drag of the panel writes to its element, and saves the place when it ends. No component is drawn again before
//! that.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    CommandTerminalPanelGeometry, CommandTerminalPanelPlaces, CommandTerminalPanelShape, OrUnknown,
};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::page::{
    self, ElementRef, Listener, SizeWatch, WebEvent, is_key, stop, use_document_capture,
    use_element_ref,
};
use kangentic_ui_hooks::input::use_keybinding::{KeybindingOptions, use_keybinding};
use kangentic_ui_hooks::reactive::{use_memo_with, use_store};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{MAXIMIZE, MINIMIZE, SQUARE_ARROW_UP_RIGHT_EXIT, SQUARE_TERMINAL, X};
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::screen::Screens;
use kangentic_ui_utils_board::terminal::command_terminal_panel::{
    PanelAreaSize, PanelPlaceInput, PanelPlaceSource, ResolvedPanelPlace,
    command_terminal_panel_shape, read_panel_places, resolve_panel_place,
};
use kangentic_ui_utils_text::look::tooltip::tip_label;
use kangentic_ui_window_manager::dnd::gesture_page::Pointer;
use kangentic_ui_window_manager::store::geometry::{ContainerSize, PixelRect};
use kangentic_ui_window_manager::terminal::browser::PageElement;
use kangentic_ui_window_manager::terminal::manager_resize_gate::ManagerResizeGesture;
use serde_json::json;
use wasm_bindgen::JsCast;
use web_sys::HtmlElement;

use crate::command_terminal_page::{CommandTerminalPage, use_command_terminal_page};
use crate::panel::panel_edge_push::{PanelWidthChange, PanelWidthRef, PanelWidthSession};

pub const COMMAND_PANEL_HEADER_HEIGHT_PX: f64 = 40.0;

/// The part of the area that one terminal took in the version before the panel.
const RELEASED_TERMINAL_SHARE: ContainerSize = ContainerSize {
    width: 0.58,
    height: 0.7,
};
const PANEL_CONTROL_ICON_PX: f64 = 16.0;
const PANEL_CONTROL_CLASS: &str = "p-1.5 text-fg-faint hover:text-fg-tertiary hover:bg-surface-hover rounded transition-colors flex-shrink-0";
const NO_FLOOR: ContainerSize = ContainerSize {
    width: 0.0,
    height: 0.0,
};

/// The panel around one terminal of the released size, in the middle.
#[must_use]
fn default_panel_geometry(
    area: ContainerSize,
    chrome: ContainerSize,
) -> CommandTerminalPanelGeometry {
    let place = |x: f64, y: f64, w: f64, h: f64| CommandTerminalPanelGeometry {
        x: x.into(),
        y: y.into(),
        w: w.into(),
        h: h.into(),
        maximized: false,
    };
    if area.width <= 0.0 || area.height <= 0.0 {
        return place(0.0, 0.0, 1.0, 1.0);
    }
    let share =
        |released: f64, whole: f64, around: f64| ((released * whole + around) / whole).min(1.0);
    let width = share(RELEASED_TERMINAL_SHARE.width, area.width, chrome.width);
    let height = share(RELEASED_TERMINAL_SHARE.height, area.height, chrome.height);
    place((1.0 - width) / 2.0, (1.0 - height) / 2.0, width, height)
}

/// An edge or a corner of the panel that the person can pull.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResizeEdge {
    N,
    S,
    E,
    W,
    Ne,
    Nw,
    Se,
    Sw,
}

impl ResizeEdge {
    const ALL: [Self; 8] = [
        Self::N,
        Self::S,
        Self::E,
        Self::W,
        Self::Ne,
        Self::Nw,
        Self::Se,
        Self::Sw,
    ];

    const fn test_id(self) -> &'static str {
        match self {
            Self::N => "command-terminal-panel-resize-n",
            Self::S => "command-terminal-panel-resize-s",
            Self::E => "command-terminal-panel-resize-e",
            Self::W => "command-terminal-panel-resize-w",
            Self::Ne => "command-terminal-panel-resize-ne",
            Self::Nw => "command-terminal-panel-resize-nw",
            Self::Se => "command-terminal-panel-resize-se",
            Self::Sw => "command-terminal-panel-resize-sw",
        }
    }

    const fn class(self) -> &'static str {
        match self {
            Self::N => "absolute z-30 top-0 left-2 right-2 h-1.5 cursor-ns-resize",
            Self::S => "absolute z-30 bottom-0 left-2 right-2 h-1.5 cursor-ns-resize",
            Self::E => "absolute z-30 right-0 top-2 bottom-2 w-1.5 cursor-ew-resize",
            Self::W => "absolute z-30 left-0 top-2 bottom-2 w-1.5 cursor-ew-resize",
            Self::Ne => "absolute z-30 right-0 top-0 h-2.5 w-2.5 cursor-nesw-resize",
            Self::Nw => "absolute z-30 left-0 top-0 h-2.5 w-2.5 cursor-nwse-resize",
            Self::Se => "absolute z-30 right-0 bottom-0 h-2.5 w-2.5 cursor-nwse-resize",
            Self::Sw => "absolute z-30 left-0 bottom-0 h-2.5 w-2.5 cursor-nesw-resize",
        }
    }

    const fn is_east(self) -> bool {
        matches!(self, Self::E | Self::Ne | Self::Se)
    }

    const fn is_south(self) -> bool {
        matches!(self, Self::S | Self::Se | Self::Sw)
    }

    const fn is_west(self) -> bool {
        matches!(self, Self::W | Self::Nw | Self::Sw)
    }

    const fn is_north(self) -> bool {
        matches!(self, Self::N | Self::Ne | Self::Nw)
    }
}

/// A terminal on half a pixel is blurred.
fn to_whole_pixels(rect: PixelRect, size: ContainerSize) -> PixelRect {
    let (left, top) = (js::round(rect.left), js::round(rect.top));
    PixelRect {
        left,
        top,
        width: js::round(rect.width).min(size.width.floor() - left),
        height: js::round(rect.height).min(size.height.floor() - top),
    }
}

/// Where a saved place is in an area of this size. It is never smaller than `min_size` where the area has room.
#[must_use]
fn to_pixels(
    geometry: &CommandTerminalPanelGeometry,
    size: ContainerSize,
    min_size: ContainerSize,
) -> PixelRect {
    if geometry.maximized {
        let whole = PixelRect {
            left: 0.0,
            top: 0.0,
            width: size.width,
            height: size.height,
        };
        return to_whole_pixels(whole, size);
    }
    let width = size
        .width
        .min(min_size.width.max(geometry.w.get() * size.width));
    let height = size
        .height
        .min(min_size.height.max(geometry.h.get() * size.height));
    let start =
        |start: f64, whole: f64, taken: f64| (start * whole).max(0.0).min((whole - taken).max(0.0));
    let rect = PixelRect {
        left: start(geometry.x.get(), size.width, width),
        top: start(geometry.y.get(), size.height, height),
        width,
        height,
    };
    to_whole_pixels(rect, size)
}

/// The place to save for a panel that stands here.
#[must_use]
fn to_geometry(rect: PixelRect, size: ContainerSize) -> CommandTerminalPanelGeometry {
    let whole = |length: f64| if length == 0.0 { 1.0 } else { length };
    let (width, height) = (whole(size.width), whole(size.height));
    CommandTerminalPanelGeometry {
        x: (rect.left / width).into(),
        y: (rect.top / height).into(),
        w: (rect.width / width).into(),
        h: (rect.height / height).into(),
        maximized: false,
    }
}

/// `start` with one edge pulled this far. The edge across from it stays.
#[must_use]
fn resize_rect(
    start: PixelRect,
    edge: ResizeEdge,
    (delta_x, delta_y): (f64, f64),
    size: ContainerSize,
    min_size: ContainerSize,
) -> PixelRect {
    let min_width = min_size.width.min(size.width);
    let min_height = min_size.height.min(size.height);
    let PixelRect {
        mut left,
        mut top,
        mut width,
        mut height,
    } = start;
    if edge.is_east() {
        width = (size.width - left).min(min_width.max(start.width + delta_x));
    }
    if edge.is_south() {
        height = (size.height - top).min(min_height.max(start.height + delta_y));
    }
    if edge.is_west() {
        let next = (start.left + start.width - min_width).min((start.left + delta_x).max(0.0));
        width = start.width + (start.left - next);
        left = next;
    }
    if edge.is_north() {
        let next = (start.top + start.height - min_height).min((start.top + delta_y).max(0.0));
        height = start.height + (start.top - next);
        top = next;
    }
    to_whole_pixels(
        PixelRect {
            left,
            top,
            width,
            height,
        },
        size,
    )
}

/// What the panel is drawn with.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Drawn {
    rect: PixelRect,
    area: ContainerSize,
    floor: ContainerSize,
    geometry: CommandTerminalPanelGeometry,
    shape: CommandTerminalPanelShape,
}

impl Drawn {
    fn has_area(&self) -> bool {
        self.area.width != 0.0 && self.area.height != 0.0
    }

    /// Whether a panel of this size fits the area.
    fn has_room_for(&self, size: ContainerSize) -> bool {
        size.width <= self.area.width && size.height <= self.area.height
    }

    /// The place to save when the least size grew past the saved one. Without it the panel would jump back when
    /// the least size is smaller again.
    fn grown_place(
        &self,
        previous_floor: ContainerSize,
        own: Option<&CommandTerminalPanelGeometry>,
    ) -> Option<CommandTerminalPanelGeometry> {
        let floor = self.floor;
        if floor.width <= previous_floor.width && floor.height <= previous_floor.height {
            return None;
        }
        let own = own.filter(|own| !own.maximized)?;
        if !self.has_area() || !self.has_room_for(floor) {
            return None;
        }
        let is_large_enough = own.w.get() * self.area.width >= floor.width
            && own.h.get() * self.area.height >= floor.height;
        (!is_large_enough).then(|| to_geometry(self.rect, self.area))
    }
}

/// The shape and the place that were shown last.
type ShownPlace = (CommandTerminalPanelShape, CommandTerminalPanelGeometry);

/// The places to save once a shape is shown: its own when it was worked out from another, and that of the shape
/// before it when it had none.
fn places_to_keep(
    places: &CommandTerminalPanelPlaces,
    resolved: &ResolvedPanelPlace,
    shape: CommandTerminalPanelShape,
    shown: Option<ShownPlace>,
) -> CommandTerminalPanelPlaces {
    let before = shown.filter(|(before, _)| *before != shape);
    let is_derived = match resolved.source {
        PanelPlaceSource::Nearest | PanelPlaceSource::Legacy => true,
        PanelPlaceSource::Default => before.is_some(),
        PanelPlaceSource::Own => false,
    };
    let mut entries = CommandTerminalPanelPlaces::new();
    if is_derived {
        entries.insert(OrUnknown::Known(shape), resolved.geometry);
    }
    if let Some((before, geometry)) = before
        && !places.contains_key(&OrUnknown::Known(before))
    {
        entries.insert(OrUnknown::Known(before), geometry);
    }
    entries
}

/// A drag of the header, or of an edge.
struct PanelGesture {
    pointer_id: i32,
    /// Where the pointer was pressed.
    start: (f64, f64),
    /// `None` moves the panel.
    edge: Option<ResizeEdge>,
    /// The panel as it was at the press.
    from: Drawn,
    /// Holds the terminals from the first move of an edge on.
    resize: RefCell<Option<ManagerResizeGesture>>,
    last: Cell<(f64, f64)>,
    listeners: RefCell<Vec<Listener>>,
}

impl PanelGesture {
    fn stop_listening(&self) {
        let listeners = self.listeners.take();
        drop(listeners);
    }

    fn end_resize(&self) {
        let resize = self.resize.take();
        if let Some(resize) = resize {
            resize.end();
        }
    }

    fn moved(&self, (x, y): (f64, f64)) -> (f64, f64) {
        (x - self.start.0, y - self.start.1)
    }

    /// How far the whole panel goes. It stays in the area.
    fn offset(&self, (delta_x, delta_y): (f64, f64)) -> (f64, f64) {
        let Drawn { rect, area, .. } = self.from;
        (
            delta_x
                .max(-rect.left)
                .min(area.width - rect.left - rect.width),
            delta_y
                .max(-rect.top)
                .min(area.height - rect.top - rect.height),
        )
    }

    fn pulled(&self, edge: ResizeEdge, delta: (f64, f64)) -> PixelRect {
        resize_rect(self.from.rect, edge, delta, self.from.area, self.from.floor)
    }
}

/// The panel on the page.
struct PanelBox {
    page: CommandTerminalPage,
    screens: Screens,
    on_resize_start: Callback<()>,
    area: ElementRef,
    panel: ElementRef,
    drawn: RefCell<Option<Drawn>>,
    gesture: RefCell<Option<Rc<PanelGesture>>>,
}

impl PanelBox {
    fn is_dragged(&self) -> bool {
        self.gesture.borrow().is_some()
    }

    fn drawn(&self) -> Option<Drawn> {
        *self.drawn.borrow()
    }

    fn write(&self, properties: &[(&str, String)]) {
        let panel = self.panel.get();
        let Some(panel) = panel
            .as_ref()
            .and_then(|panel| panel.dyn_ref::<HtmlElement>())
        else {
            return;
        };
        for (name, value) in properties {
            // Fails only for a style that cannot be written, such as a computed one.
            let _ = panel.style().set_property(name, value);
        }
    }

    fn apply(&self, rect: PixelRect) {
        self.write(&[
            ("left", format!("{}px", rect.left)),
            ("top", format!("{}px", rect.top)),
            ("width", format!("{}px", rect.width)),
            ("height", format!("{}px", rect.height)),
        ]);
    }

    fn save(&self, shape: CommandTerminalPanelShape, geometry: CommandTerminalPanelGeometry) {
        let entries = std::iter::once((OrUnknown::Known(shape), geometry)).collect();
        self.page
            .configs
            .save_command_terminal_panel_places(entries);
    }

    /// Changes the size of the panel, and has the terminals keep their picture over it.
    fn change_layout(&self, change: impl FnOnce()) {
        let area = self.area.get().map(PageElement);
        self.page
            .windows
            .layouts
            .run_layout_change(area.as_ref(), change);
    }

    fn toggle_maximized(&self) {
        let Some(drawn) = self.drawn() else {
            return;
        };
        {
            let _screens = self.screens.enter();
            self.on_resize_start.call(());
        }
        let geometry = CommandTerminalPanelGeometry {
            maximized: !drawn.geometry.maximized,
            ..drawn.geometry
        };
        self.change_layout(|| self.save(drawn.shape, geometry));
    }

    /// Puts the panel back where the drag found it.
    fn release(&self, gesture: &PanelGesture) {
        gesture.stop_listening();
        self.write(&[("transform", String::new())]);
        if gesture.edge.is_some() {
            self.apply(gesture.from.rect);
        }
        gesture.end_resize();
    }

    /// Gives the drag up. Gives whether there was one.
    fn cancel(&self) -> bool {
        let gesture = self.gesture.take();
        if let Some(gesture) = &gesture {
            self.release(gesture);
        }
        gesture.is_some()
    }

    fn end(&self, commit: bool, at: (f64, f64)) {
        let Some(gesture) = self.gesture.take() else {
            return;
        };
        let delta = gesture.moved(at);
        if !commit || delta == (0.0, 0.0) {
            self.release(&gesture);
            return;
        }
        let Drawn {
            rect, area, shape, ..
        } = gesture.from;
        let Some(edge) = gesture.edge else {
            self.release(&gesture);
            let (x, y) = gesture.offset(delta);
            let moved = PixelRect {
                left: rect.left + x,
                top: rect.top + y,
                ..rect
            };
            self.save(shape, to_geometry(moved, area));
            return;
        };
        let pulled = gesture.pulled(edge, delta);
        gesture.stop_listening();
        self.change_layout(|| {
            self.apply(pulled);
            self.save(shape, to_geometry(pulled, area));
            gesture.end_resize();
        });
    }

    fn on_move(self: &Rc<Self>, gesture: &Rc<PanelGesture>, at: (f64, f64)) {
        gesture.last.set(at);
        let delta = gesture.moved(at);
        let Some(edge) = gesture.edge else {
            let (x, y) = gesture.offset(delta);
            // Makes -0 a 0, which JavaScript writes with no sign.
            let transform = format!("translate3d({}px, {}px, 0)", x + 0.0, y + 0.0);
            self.write(&[("transform", transform)]);
            return;
        };
        if gesture.resize.borrow().is_none() {
            let abandon = {
                let (panel, gesture) = (Rc::downgrade(self), Rc::downgrade(gesture));
                move || {
                    let (Some(panel), Some(gesture)) = (panel.upgrade(), gesture.upgrade()) else {
                        return;
                    };
                    let is_open = panel
                        .gesture
                        .borrow()
                        .as_ref()
                        .is_some_and(|open| Rc::ptr_eq(open, &gesture));
                    if is_open {
                        panel.end(true, gesture.last.get());
                    }
                }
            };
            let gate = self.page.windows.resizes.gate();
            let held = gate.begin("command-terminal-panel", gesture.pointer_id, abandon);
            gesture.resize.replace(Some(held));
        }
        self.apply(gesture.pulled(edge, delta));
    }

    fn begin(self: &Rc<Self>, pointer: Pointer, edge: Option<ResizeEdge>) {
        let (Some(window), Some(from)) = (page::window(), self.drawn()) else {
            return;
        };
        let on = |call: fn(&Rc<Self>, &Rc<PanelGesture>, Pointer)| {
            let panel = Rc::clone(self);
            move |event: web_sys::Event| {
                // The handler may be dropped while it runs.
                let panel = Rc::clone(&panel);
                let gesture = panel.gesture.borrow().clone();
                let at = Pointer::of(&event).filter(|at| at.id == pointer.id);
                if let (Some(gesture), Some(at)) = (gesture, at) {
                    call(&panel, &gesture, at);
                }
            }
        };
        let blurred = Rc::clone(self);
        let listeners = vec![
            Listener::bubble(
                &window,
                "pointermove",
                on(|panel, gesture, at| panel.on_move(gesture, (at.x, at.y))),
            ),
            Listener::bubble(
                &window,
                "pointerup",
                on(|panel, _, at| panel.end(true, (at.x, at.y))),
            ),
            Listener::bubble(
                &window,
                "pointercancel",
                on(|panel, _, at| panel.end(false, (at.x, at.y))),
            ),
            Listener::bubble(&window, "blur", move |_| {
                Rc::clone(&blurred).end(false, (0.0, 0.0));
            }),
        ];
        let start = (pointer.x, pointer.y);
        self.gesture.replace(Some(Rc::new(PanelGesture {
            pointer_id: pointer.id,
            start,
            edge,
            from,
            resize: RefCell::default(),
            last: Cell::new(start),
            listeners: RefCell::new(listeners),
        })));
    }
}

impl PanelWidthChange for Rc<PanelBox> {
    fn begin(&self, spill_left: bool) -> Option<Rc<dyn PanelWidthSession>> {
        let from = self.drawn()?;
        if from.geometry.maximized || self.is_dragged() {
            return None;
        }
        Some(Rc::new(WidthSession {
            panel: Rc::clone(self),
            from,
            spill_left,
            rect: Cell::default(),
            is_open: Cell::new(true),
        }))
    }
}

/// The rail pushes on the right edge of the panel.
struct WidthSession {
    panel: Rc<PanelBox>,
    from: Drawn,
    spill_left: bool,
    /// `None` until the first push.
    rect: Cell<Option<PixelRect>>,
    is_open: Cell<bool>,
}

impl PanelWidthSession for WidthSession {
    fn resize(&self, delta: f64) -> f64 {
        if !self.is_open.get() {
            return 0.0;
        }
        let Drawn {
            rect: start, area, ..
        } = self.from;
        let mut next = resize_rect(start, ResizeEdge::E, (delta, 0.0), area, NO_FLOOR);
        let short = delta - (next.width - start.width);
        if self.spill_left && short > 0.0 {
            next = resize_rect(next, ResizeEdge::W, (-short, 0.0), area, NO_FLOOR);
        }
        self.rect.set(Some(next));
        self.panel.apply(next);
        next.width - start.width
    }

    fn commit(&self) {
        if !self.is_open.replace(false) {
            return;
        }
        if let Some(rect) = self.rect.get() {
            self.panel
                .save(self.from.shape, to_geometry(rect, self.from.area));
        }
    }

    fn cancel(&self) {
        if self.is_open.replace(false) {
            self.panel.apply(self.from.rect);
        }
    }
}

fn is_in_button(event: &web_sys::Event) -> bool {
    let target = event
        .target()
        .and_then(|target| target.dyn_into::<web_sys::Element>().ok());
    target.is_some_and(|target| target.closest("button").ok().flatten().is_some())
}

/// The size of the area the panel is in, once it has one.
fn use_area_size(area: &ElementRef) -> (ContainerSize, Callback<MountedEvent>) {
    let mut size = use_signal(ContainerSize::default);
    let watch = use_hook(|| Rc::new(RefCell::new(None::<SizeWatch>)));
    let area = area.clone();
    let place = use_callback(move |event: MountedEvent| {
        area.keep(&event);
        let Some(element) = area.get() else {
            return;
        };
        let mut measure = {
            let element = element.clone();
            move || {
                let next = ContainerSize {
                    width: element.client_width().into(),
                    height: element.client_height().into(),
                };
                let is_shown = next.width != 0.0 && next.height != 0.0;
                if is_shown && *size.peek() != next {
                    size.set(next);
                }
            }
        };
        measure();
        let watches = SizeWatch::new(measure);
        if let Some(watches) = &watches {
            watches.watch(&element);
        }
        watch.replace(watches);
    });
    (size(), place)
}

const fn area_size(size: ContainerSize) -> PanelAreaSize {
    PanelAreaSize {
        width: size.width,
        height: size.height,
    }
}

#[component]
pub fn CommandTerminalPanel(
    onhide: Callback<()>,
    rail: Element,
    /// Hears of the element that the terminals go in.
    onterminalareaready: Callback<ElementRef>,
    /// The least size for what the panel shows now.
    min_size: ContainerSize,
    terminal_count: usize,
    /// The least size when no terminal is expanded. A place is saved for that one.
    place_min_size: ContainerSize,
    terminal_area_min_width: String,
    /// Runs before the size changes.
    onresizestart: Callback<()>,
    /// The panel puts in here how its width can change.
    width_change: PanelWidthRef,
    /// What the panel has around one terminal.
    chrome: ContainerSize,
    onopeninnewwindow: Callback<()>,
    open_in_new_window_disabled_reason: Option<String>,
) -> Element {
    let page = use_command_terminal_page();
    let area = use_element_ref();
    let terminal_area = use_element_ref();
    let (area_size_now, place_area) = use_area_size(&area);
    let (saved, legacy) = use_store(page.configs.store(), |state| {
        let config = &state.global_config;
        (
            config.command_terminal_panel_by_shape.clone(),
            config.command_terminal_panel,
        )
    });
    let shape = command_terminal_panel_shape(terminal_count);
    let places = use_memo_with(saved, |saved| Shared::new(read_panel_places(&json!(saved))));
    let resolved = resolve_panel_place(&PanelPlaceInput {
        places: &places,
        legacy: legacy.as_ref(),
        shape,
        area: area_size(area_size_now),
        min_size: area_size(place_min_size),
        default_geometry: &default_panel_geometry(area_size_now, chrome),
    });
    let geometry = resolved.geometry;
    let rect = to_pixels(&geometry, area_size_now, min_size);
    let drawn = Drawn {
        rect,
        area: area_size_now,
        floor: min_size,
        geometry,
        shape,
    };

    let panel = use_hook(|| {
        Rc::new(PanelBox {
            page: page.clone(),
            screens: Screens::here(),
            on_resize_start: onresizestart,
            area: area.clone(),
            panel: ElementRef::default(),
            drawn: RefCell::default(),
            gesture: RefCell::default(),
        })
    });
    let shown = use_hook(|| Rc::new(RefCell::new(None::<ShownPlace>)));
    // After each drawing, once the page has it: a `useLayoutEffect` with no list.
    dioxus::core::queue_effect({
        let panel = Rc::clone(&panel);
        move || {
            let previous = panel.drawn.replace(Some(drawn));
            let own = places.get(&OrUnknown::Known(shape));
            let previous_floor = previous.map_or(drawn.floor, |previous| previous.floor);
            let grown = drawn
                .grown_place(previous_floor, own)
                .filter(|_| !panel.is_dragged());
            if let Some(grown) = grown {
                panel.save(shape, grown);
            }

            if terminal_count == 0 || !drawn.has_area() {
                return;
            }
            let before = shown.replace(Some((shape, geometry)));
            if panel.is_dragged() || !drawn.has_room_for(place_min_size) {
                return;
            }
            let entries = places_to_keep(&places, &resolved, shape, before);
            if !entries.is_empty() {
                panel
                    .page
                    .configs
                    .save_command_terminal_panel_places(entries);
            }
        }
    });
    use_hook(|| width_change.set(Some(Rc::new(Rc::clone(&panel)))));
    use_drop({
        let panel = Rc::clone(&panel);
        move || {
            width_change.set(None);
            panel.cancel();
        }
    });
    use_document_capture(true, "keydown", {
        let panel = Rc::clone(&panel);
        move |event| {
            if is_key(&event, "Escape") && panel.is_dragged() {
                event.stop_immediate_propagation();
                panel.cancel();
            }
        }
    });
    use_keybinding(
        "panel.maximize",
        {
            let panel = Rc::clone(&panel);
            move |_| panel.toggle_maximized()
        },
        KeybindingOptions {
            capture: true,
            ..KeybindingOptions::default()
        },
    );

    let is_maximized = geometry.maximized;
    let panel_class = if is_maximized {
        "absolute flex flex-col overflow-hidden bg-surface-raised border border-edge pointer-events-auto rounded-none"
    } else {
        "absolute flex flex-col overflow-hidden bg-surface-raised border border-edge pointer-events-auto rounded-lg shadow-2xl"
    };
    let header_cursor = if is_maximized {
        ""
    } else {
        "cursor-grab active:cursor-grabbing"
    };
    let is_window_disabled = open_in_new_window_disabled_reason.is_some();
    let window_tip = t!("Move to its own window");
    let window_label = tip_label(
        is_window_disabled,
        open_in_new_window_disabled_reason.as_deref(),
        Some(&window_tip),
    )
    .to_owned();
    let maximize_name = if is_maximized {
        t!("Restore panel")
    } else {
        t!("Maximize panel")
    };
    let maximize_label = maximize_name.clone();
    let press_header = {
        let panel = Rc::clone(&panel);
        move |event: PointerEvent| {
            let Some(event) = event.web() else {
                return;
            };
            let pointer = Pointer::of(&event).filter(|pointer| pointer.button == 0);
            let is_free = !is_maximized && !panel.is_dragged() && !is_in_button(&event);
            if let Some(pointer) = pointer.filter(|_| is_free) {
                panel.begin(pointer, None);
            }
        }
    };
    let double_click = {
        let panel = Rc::clone(&panel);
        move |event: MouseEvent| {
            if event.web().is_some_and(|event| !is_in_button(&event)) {
                panel.toggle_maximized();
            }
        }
    };
    let toggle = Rc::clone(&panel);
    let edges = ResizeEdge::ALL.into_iter().filter(|_| !is_maximized);
    rsx! {
        div {
            onmounted: move |event| place_area.call(event),
            class: "absolute inset-0 pointer-events-none",
            "data-testid": "command-terminal-panel-area",
            "data-terminal-layout-scope": "",
            if area_size_now.width > 0.0 {
                div {
                    onmounted: {
                        let element = panel.panel.clone();
                        move |event| element.keep(&event)
                    },
                    class: panel_class,
                    left: "{rect.left}px",
                    top: "{rect.top}px",
                    width: "{rect.width}px",
                    height: "{rect.height}px",
                    "data-testid": "command-terminal-panel",
                    "data-maximized": if is_maximized { "true" } else { "false" },
                    div {
                        class: "flex items-center gap-2.5 pl-3.5 pr-2 border-b border-edge flex-shrink-0 select-none {header_cursor}",
                        height: "{COMMAND_PANEL_HEADER_HEIGHT_PX}px",
                        onpointerdown: press_header,
                        onmousedown: move |event| event.prevent_default(),
                        ondoubleclick: double_click,
                        "data-testid": "command-terminal-panel-header",
                        Icon { icon: SQUARE_TERMINAL, size: 14.0, class: "text-fg-muted flex-shrink-0" }
                        span { class: "flex-1 min-w-0 truncate text-[13px] font-semibold text-fg",
                            {t!("Command Terminal")}
                        }
                        Tooltip {
                            label: window_label,
                            draw: move |tip: Vec<Attribute>| rsx! {
                                button {
                                    r#type: "button",
                                    onclick: move |_| onopeninnewwindow.call(()),
                                    disabled: is_window_disabled,
                                    class: "{PANEL_CONTROL_CLASS} disabled:cursor-not-allowed disabled:opacity-40 disabled:hover:bg-transparent disabled:hover:text-fg-faint",
                                    "aria-label": t!("Open in new window"),
                                    "data-testid": "command-terminal-panel-pop-out",
                                    ..tip,
                                    Icon { icon: SQUARE_ARROW_UP_RIGHT_EXIT, size: PANEL_CONTROL_ICON_PX }
                                }
                            },
                        }
                        Tooltip {
                            label: maximize_label,
                            keys: "panel.maximize".to_owned(),
                            draw: move |tip: Vec<Attribute>| {
                                let toggle = Rc::clone(&toggle);
                                rsx! {
                                    button {
                                        r#type: "button",
                                        onclick: move |_| toggle.toggle_maximized(),
                                        class: PANEL_CONTROL_CLASS,
                                        "aria-label": maximize_name.clone(),
                                        "data-testid": "command-terminal-panel-maximize",
                                        ..tip,
                                        if is_maximized {
                                            Icon { icon: MINIMIZE, size: PANEL_CONTROL_ICON_PX }
                                        } else {
                                            Icon { icon: MAXIMIZE, size: PANEL_CONTROL_ICON_PX }
                                        }
                                    }
                                }
                            },
                        }
                        Tooltip {
                            label: t!("Hide panel"),
                            keys: "panel.close".to_owned(),
                            draw: move |tip: Vec<Attribute>| rsx! {
                                button {
                                    r#type: "button",
                                    onclick: move |_| onhide.call(()),
                                    class: PANEL_CONTROL_CLASS,
                                    "aria-label": t!("Hide Command Terminal"),
                                    "data-testid": "command-terminal-panel-hide",
                                    ..tip,
                                    Icon { icon: X, size: PANEL_CONTROL_ICON_PX }
                                }
                            },
                        }
                    }
                    div { class: "flex flex-1 min-h-0",
                        {rail}
                        div {
                            onmounted: move |event| {
                                terminal_area.keep(&event);
                                onterminalareaready.call(terminal_area.clone());
                            },
                            class: "relative flex-1",
                            min_width: terminal_area_min_width,
                            "data-testid": "command-terminal-area",
                        }
                    }
                    for edge in edges {
                        div {
                            key: "{edge.test_id()}",
                            class: edge.class(),
                            onpointerdown: {
                                let panel = Rc::clone(&panel);
                                move |event: PointerEvent| {
                                    let pointer = event.web().and_then(|event| Pointer::of(&event));
                                    let pointer = pointer.filter(|pointer| pointer.button == 0);
                                    let Some(pointer) = pointer.filter(|_| !panel.is_dragged()) else {
                                        return;
                                    };
                                    stop(&event);
                                    event.prevent_default();
                                    onresizestart.call(());
                                    panel.begin(pointer, Some(edge));
                                }
                            },
                            "data-testid": edge.test_id(),
                            "aria-hidden": "true",
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(x: f64, y: f64, w: f64, h: f64) -> CommandTerminalPanelGeometry {
        CommandTerminalPanelGeometry {
            x: x.into(),
            y: y.into(),
            w: w.into(),
            h: h.into(),
            maximized: false,
        }
    }

    const fn size(width: f64, height: f64) -> ContainerSize {
        ContainerSize { width, height }
    }

    fn drawn(own: &CommandTerminalPanelGeometry, floor: ContainerSize) -> Drawn {
        let area = size(1000.0, 800.0);
        Drawn {
            rect: to_pixels(own, area, floor),
            area,
            floor,
            geometry: *own,
            shape: CommandTerminalPanelShape::Two,
        }
    }

    #[test]
    fn a_floor_that_grew_past_the_saved_place_saves_the_larger_one() {
        let own = place(0.25, 0.25, 0.5, 0.5);
        let grown = drawn(&own, size(700.0, 300.0)).grown_place(size(400.0, 300.0), Some(&own));
        assert_eq!(grown, Some(place(0.25, 0.25, 0.7, 0.5)));
    }

    #[test]
    fn a_floor_that_is_no_larger_or_has_no_room_saves_nothing() {
        let own = place(0.25, 0.25, 0.5, 0.5);
        let same = drawn(&own, size(700.0, 300.0)).grown_place(size(700.0, 300.0), Some(&own));
        let too_large =
            drawn(&own, size(1100.0, 300.0)).grown_place(size(400.0, 300.0), Some(&own));
        let fits = drawn(&own, size(450.0, 300.0)).grown_place(size(400.0, 300.0), Some(&own));
        let not_saved = drawn(&own, size(700.0, 300.0)).grown_place(size(400.0, 300.0), None);
        assert_eq!([same, too_large, fits, not_saved], [None; 4]);
    }

    #[test]
    fn a_place_saved_on_a_larger_screen_is_moved_inside_a_smaller_one() {
        let saved = place(0.6, 0.7, 0.5, 0.5);
        let rect = |left, top, width, height| PixelRect {
            left,
            top,
            width,
            height,
        };
        let floor = size(630.0, 200.0);
        let inside = to_pixels(&saved, size(800.0, 500.0), floor);
        assert_eq!(inside, rect(170.0, 250.0, 630.0, 250.0));
        let too_small = to_pixels(&saved, size(600.0, 150.0), floor);
        assert_eq!(too_small, rect(0.0, 0.0, 600.0, 150.0));
    }

    #[test]
    fn a_new_shape_keeps_its_place_and_the_one_before_it() {
        use CommandTerminalPanelShape::{One, Two};
        let (first, second) = (place(0.1, 0.1, 0.5, 0.5), place(0.0, 0.1, 0.9, 0.5));
        let resolved = |source| ResolvedPanelPlace {
            geometry: second,
            source,
        };
        let keep = |source, shown| {
            let kept = places_to_keep(
                &CommandTerminalPanelPlaces::new(),
                &resolved(source),
                Two,
                shown,
            );
            kept.into_iter().collect::<Vec<_>>()
        };
        let both = vec![
            (OrUnknown::Known(Two), second),
            (OrUnknown::Known(One), first),
        ];
        assert_eq!(keep(PanelPlaceSource::Default, Some((One, first))), both);
        assert_eq!(keep(PanelPlaceSource::Default, None), Vec::new());
        assert_eq!(keep(PanelPlaceSource::Legacy, None), both[..1]);
        assert_eq!(keep(PanelPlaceSource::Own, Some((One, first))), both[1..]);
    }
}
