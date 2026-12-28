//! Both texts side by side or in one, and what connects them. A port of `diffEditorWidget.js` and its parts.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::Closure;
use wasm_bindgen_futures::spawn_local;
use web_sys::{Element, EventTarget, MouseEvent, ResizeObserver, ResizeObserverEntry, WheelEvent};

use super::app::Spot;
use super::banner::Bannering;
use super::find::{FindMemory, Finding};
use super::folds::{Barred, Folding};
use super::font::{FontStyle, Platform};
use super::hover::Hovering;
use super::links::Linking;
use super::listen::{Listener, Order};
use super::marks::Marking;
use super::menu::{MenuView, Sign};
use super::message::Telling;
use super::mouse::Mouse;
use super::node::Node;
use super::pace::{PIECE, PagePace, breathe, take_turns, while_wanted};
use super::quick::Quick;
use super::resize::Resizing;
use super::ruler::Canvas;
use super::side::{Maker, SideView, ViewZone, ZoneNodes};
use super::styles::{self, Colors};
use super::timer::{Frame, Timer};
use super::tip::Tip;
use super::unusual::Boxing;
use super::{Error, aria, document, now};
use crate::compare::{Algorithm, CompareOptions, compare_texts};
use crate::ranges::{Change, LinesDiff, Position, Range};
use crate::tokens::{LanguageId, Theme};
use crate::view::align::{Filling, LineZone, LineZones, added_heights, align, zones};
use crate::view::coloring::Coloring;
use crate::view::cursor::Selection;
use crate::view::cursors::Cursors;
use crate::view::deleted::{
    DeletedLines, DeletedSize, DrawnDeletedLines, draw_deleted_lines, measure_deleted_lines,
};
use crate::view::folds::{FoldOptions, Folds};
use crate::view::layout::Zone;
use crate::view::menu::{SIGN_CLASS, sign_style};
use crate::view::overlays::{Decoration, Look};
use crate::view::pane::{Injections, LONGEST_LINE, Owner, Pane, PaneOptions, ROW_HEIGHT, Sizes};
use crate::view::ruler::Ruler;
use crate::view::scroll::{Axis, Bar, STICKY_LINES, Wheel, float, whole};
use crate::view::swatches::{Swatch, swatches};
use crate::view::text::Text;
use crate::view::wrap::{Breaks, CharacterWidths, Injected, Side as BreakSide, as_float};

/// How wide the marks beside both texts are, and those of one.
/// Neither side of a viewer counts as less than this: `measureReferenceDomElement`.
const SMALLEST: f64 = 5.0;
const OVERVIEW: i64 = 30;
const ONE_OVERVIEW: i64 = 15;
/// The least width of a side.
const NARROWEST: f64 = 100.0;
/// Up to this width both texts are shown in one, when that is allowed.
pub(super) const INLINE_UP_TO: f64 = 900.0;
/// How long the widths of rows that need a look at the page can wait, in milliseconds.
const WIDTHS_WAIT: i32 = 200;
/// How wide the square before a color is with its margins, in ems.
const SWATCH_WIDTH: f64 = 1.2;
pub(super) const FONT_SIZE: u32 = 12;
/// Until a scrollbar goes away again.
const BAR_WAIT: i32 = 500;
/// `contextLineCount` and `minimumLineCount`
pub(super) const FOLDS: FoldOptions = FoldOptions {
    context: 3,
    fewest: 3,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Original,
    Modified,
}

impl Side {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Original => "original",
            Self::Modified => "modified",
        }
    }

    #[must_use]
    pub fn other(self) -> Self {
        match self {
            Self::Original => Self::Modified,
            Self::Modified => Self::Original,
        }
    }
}

/// How the comparison is shown.
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub is_side_by_side: bool,
    /// Whether both texts are shown in one when there is little room.
    pub is_inline_when_narrow: bool,
    pub wraps: bool,
    pub ignores_trim_whitespace: bool,
    pub hides_unchanged: bool,
    /// Whether the lines a place is inside of stand still at the top. Hiding what is unchanged turns it off.
    pub has_sticky_lines: bool,
    pub algorithm: Algorithm,
    /// Milliseconds.
    pub max_computation_time: f64,
    pub theme: Theme,
    pub font_family: String,
}

/// What the app hears of.
#[derive(Debug)]
pub enum Event {
    /// The texts were compared.
    Compared,
    Scrolled(Side),
    /// A text has another size, or its parts are elsewhere in it.
    Resized(Side),
    /// A button of the mouse went down on a text.
    Pressed {
        side: Side,
        event: MouseEvent,
        spot: Spot,
    },
    /// All lines of a text have their colors.
    Colored(Side),
    /// A link was clicked that leads out of the app.
    Followed(String),
    /// It could not be drawn.
    Failed(Error),
}

type Told = Box<dyn Fn(Event)>;
type Work = Box<dyn FnOnce(&mut State) -> Result<(), Error>>;
/// Watches the size of the viewer, and what it calls.
type Watcher = (ResizeObserver, Closure<dyn FnMut(js_sys::Array)>);

pub(super) struct Inner {
    state: RefCell<State>,
    /// What came while the state was in use, as a focus that moves while the viewer moves it.
    waiting: RefCell<Vec<Work>>,
    told: Told,
}

/// The viewer. It goes away with this.
pub struct DiffEditor(Rc<Inner>);

struct Overview {
    root: Node,
    viewport: Node,
    canvases: [Canvas; 2],
}

pub(super) struct State {
    root: Node,
    pub sides: [SideView; 2],
    overview: Overview,
    pub sash: Node,
    pub options: Options,
    pub platform: Platform,
    font: FontStyle,
    colors: Colors,
    size: (f64, f64),
    /// Where the bar between the texts was dragged to, as a part of the width.
    pub split: Option<f64>,
    pub mouse: Mouse,
    pub resizing: Resizing,
    /// It was made wider by hand, and is inline until it is asked for both sides again.
    pub stays_inline: bool,
    pub is_side_by_side: bool,
    /// The texts were put beside each other again since they are here. The original aligns them before it sizes them
    /// from then on, and sizes them first until then. With wrapped lines that ends in another place.
    aligns_first: bool,
    /// Only how the texts are compared was changed last.
    guesses_tabs: bool,
    diff: Option<LinesDiff>,
    pub folds: Folds,
    pub barred: Option<Barred>,
    pub folding: Option<Folding>,
    pub marking: [Marking; 2],
    pub hovering: [Hovering; 2],
    pub telling: [Telling; 2],
    pub bannering: [Bannering; 2],
    pub linking: [Linking; 2],
    pub linking_soon: Option<Timer>,
    pub boxing: Boxing,
    pub finding: [Finding; 2],
    pub quick: [Quick; 2],
    pub menu: Option<MenuView>,
    /// The sign beside the deleted lines the pointer was on last.
    pub sign: Option<Sign>,
    pub memory: FindMemory,
    /// The hint of a button of a find widget.
    pub tip: Option<Tip>,
    /// The text and the selection whose word was marked last.
    pub marked_word: Option<(Side, Selection)>,
    /// The cursors as they were last looked at.
    pub cursors: [Cursors; 2],
    /// The zones that align the texts, as they were last made.
    aligned: Option<LineZones>,
    /// The deleted lines stay as they are drawn once the original text has its colors.
    keeps_deleted: bool,
    /// The colors the deleted lines are drawn in, when those are not the ones the original text has now.
    deleted_coloring: Option<Coloring>,
    /// Counts the comparisons and the colorings. One that was overtaken is dropped.
    comparison: Rc<Cell<u64>>,
    is_comparing: bool,
    coloring: u64,
    is_colored: [bool; 2],
    /// When it was drawn last.
    drawn_at: f64,
    pub wants_frame: bool,
    pub wants_overview: bool,
    frame: Option<Frame>,
    swatching: Option<Timer>,
    widths: Option<Timer>,
    hiding: [Option<Timer>; 2],
    is_over: [bool; 2],
    /// How far each text was scrolled when that was last looked at.
    seen: [(i64, i64); 2],
    /// How large each text was when that was last looked at.
    seen_sizes: [Sizes; 2],
    pub events: Vec<Event>,
    pub itself: Weak<Inner>,
    listeners: Vec<Listener>,
    watcher: Option<Watcher>,
}

impl Inner {
    /// Runs something on the state, then draws and tells the app what it asked for.
    fn act(self: &Rc<Self>, work: impl FnOnce(&mut State) -> Result<(), Error> + 'static) {
        self.waiting.borrow_mut().push(Box::new(work));
        while let Ok(mut state) = self.state.try_borrow_mut() {
            let next = {
                let mut waiting = self.waiting.borrow_mut();
                if waiting.is_empty() {
                    break;
                }
                waiting.remove(0)
            };
            if let Err(error) = next(&mut state)
                .and_then(|()| state.follow_cursors())
                .and_then(|()| state.follow_scrolls())
                .and_then(|_| state.ask_for_frame())
            {
                state.events.push(Event::Failed(error));
            }
            state.follow_sizes();
            let events = std::mem::take(&mut state.events);
            drop(state);
            for event in events {
                (self.told)(event);
            }
        }
    }
}

/// Runs something on the state of a viewer that is still there.
pub(super) fn act(
    inner: &Weak<Inner>,
    work: impl FnOnce(&mut State) -> Result<(), Error> + 'static,
) {
    if let Some(inner) = inner.upgrade() {
        inner.act(work);
    }
}

/// Where a text stands in the lists of two.
pub(super) fn at(side: Side) -> usize {
    match side {
        Side::Original => 0,
        Side::Modified => 1,
    }
}

pub(super) const BOTH: [Side; 2] = [Side::Original, Side::Modified];

/// How far a wheel was turned.
pub(super) fn wheel_of(event: &WheelEvent) -> Wheel {
    let notches = |name: &str, distance: f64| {
        // Chromium and WebKit also say how far a wheel turned, and monaco goes by that.
        let turned = js_sys::Reflect::get(event, &name.into()).ok();
        turned
            .and_then(|turned| turned.as_f64())
            .map_or(-distance / 40.0, |turned| turned / 120.0)
    };
    Wheel {
        across: notches("wheelDeltaX", event.delta_x()),
        down: notches("wheelDeltaY", event.delta_y()),
        shift: event.shift_key(),
        alt: event.alt_key(),
    }
}

/// How long after a frame another one is likely, in milliseconds.
const MOVING: f64 = 100.0;

/// What the coloring waits for between two pieces.
#[derive(Clone, Copy)]
enum Rest {
    Frame,
    Turn,
}

/// How large the viewer is, in whole pixels.
fn room_of(element: &web_sys::Element) -> (f64, f64) {
    let side = |pixels: i32| f64::from(pixels).max(SMALLEST);
    (side(element.client_width()), side(element.client_height()))
}

impl DiffEditor {
    #[must_use]
    pub fn is_comparing(&self) -> bool {
        self.with(|state| state.is_comparing)
    }

    /// Shows two texts in an element, as large as it is. All viewers of an app get the same `memory`.
    pub fn mount(
        parent: &Element,
        (original, modified): (&str, &str),
        language: LanguageId,
        options: Options,
        memory: &FindMemory,
        told: impl Fn(Event) + 'static,
    ) -> Result<Self, Error> {
        styles::install(&document()?, options.theme)?;
        aria::install()?;
        let mut root = Node::new("div", "")?;
        root.styles(&[("position", "relative"), ("height", "100%")]);
        parent.append_child(&root.element)?;
        let platform = Platform::here();
        let font = FontStyle::new(&options.font_family, FONT_SIZE, platform);
        let measured = font.measure(platform)?;
        let known = memory.open(language);
        let side = |side: Side, text: &str| {
            let coloring = Coloring::new(known, language, options.theme);
            let pane = Pane::new(Text::new(text), coloring, measured, PaneOptions::default());
            SideView::new(side, pane, &font, options.theme)
        };
        let sides = [
            side(Side::Original, original)?,
            side(Side::Modified, modified)?,
        ];
        let mut sash = Node::new(
            "div",
            if platform == Platform::Mac {
                "monaco-sash mac vertical"
            } else {
                "monaco-sash vertical"
            },
        )?;
        sash.style("top", "0px");
        let overview = Overview::new()?;
        for child in [&sides[0].outer, &sides[1].outer, &overview.root] {
            root.add(child)?;
        }
        let size = room_of(&root.element);
        let inner = Rc::new_cyclic(|itself| Inner {
            state: RefCell::new(State {
                root,
                sides,
                overview,
                sash,
                colors: styles::colors(options.theme),
                options,
                platform,
                font,
                size,
                split: None,
                mouse: Mouse::default(),
                resizing: Resizing::default(),
                stays_inline: false,
                is_side_by_side: true,
                aligns_first: false,
                guesses_tabs: false,
                diff: None,
                folds: Folds::default(),
                barred: None,
                folding: None,
                marking: Default::default(),
                hovering: Default::default(),
                telling: Default::default(),
                bannering: Default::default(),
                linking: Default::default(),
                linking_soon: None,
                boxing: Boxing::default(),
                finding: BOTH.map(|_| Finding::new(memory)),
                quick: Default::default(),
                menu: None,
                sign: None,
                memory: memory.clone(),
                tip: None,
                marked_word: None,
                cursors: Default::default(),
                aligned: None,
                keeps_deleted: false,
                deleted_coloring: None,
                comparison: Rc::default(),
                is_comparing: false,
                coloring: 0,
                is_colored: [false; 2],
                drawn_at: f64::NEG_INFINITY,
                wants_frame: true,
                wants_overview: true,
                frame: None,
                swatching: None,
                widths: None,
                hiding: [None, None],
                is_over: [false; 2],
                seen: [(0, 0); 2],
                seen_sizes: [Sizes::default(); 2],
                events: Vec::new(),
                itself: Weak::clone(itself),
                listeners: Vec::new(),
                watcher: None,
            }),
            waiting: RefCell::new(Vec::new()),
            told: Box::new(told),
        });
        let started = inner.state.borrow_mut().start();
        started?;
        Ok(Self(inner))
    }

    /// Looks at the state. The app is only called while nothing changes it.
    pub(super) fn with<T>(&self, look: impl FnOnce(&State) -> T) -> T {
        look(&self.0.state.borrow())
    }

    pub(super) fn act(&self, work: impl FnOnce(&mut State) -> Result<(), Error> + 'static) {
        self.0.act(work);
    }

    /// Puts two other texts in the place of the ones shown.
    pub fn replace(&self, original: &str, modified: &str, language: LanguageId) {
        let texts = [original.to_owned(), modified.to_owned()];
        self.act(move |state| state.replace(&texts, language));
    }

    pub fn configure(&self, change: impl FnOnce(&mut Options) + 'static) {
        self.act(move |state| {
            let mut options = state.options.clone();
            change(&mut options);
            state.configure(options)
        });
    }

    /// The changes, or nothing before the texts were compared.
    #[must_use]
    pub fn changes(&self) -> Option<Vec<Change>> {
        self.with(|state| Some(state.diff.as_ref()?.changes.clone()))
    }

    /// How far the text is scrolled across and down.
    #[must_use]
    pub fn scroll_position(&self, side: Side) -> (i64, i64) {
        self.with(|state| state.pane(side).scroll_position())
    }

    pub fn scroll_to(&self, side: Side, across: Option<i64>, down: Option<i64>) {
        self.act(move |state| {
            state.scroll(side, across, down);
            Ok(())
        });
    }
}

impl Drop for DiffEditor {
    fn drop(&mut self) {
        // The app can let go of it from within an event, while the state is in use. Then the listeners keep the
        // elements for as long as that takes.
        if let Ok(mut state) = self.0.state.try_borrow_mut() {
            state.root.element.remove();
            state.listeners.clear();
            if let Some((observer, _)) = state.watcher.take() {
                observer.disconnect();
            }
            state.stop_selecting();
            // What it took from the page while it was dragged goes back.
            state.stop_splitting().ok();
            state.finding = BOTH.map(|_| Finding::new(&state.memory));
            state.quick = Default::default();
            state.tip = None;
            state.frame = None;
            state.comparison.set(state.comparison.get() + 1);
            state.coloring += 1;
        }
    }
}

impl Overview {
    fn new() -> Result<Self, Error> {
        let mut root = Node::new("div", "diffOverview")?;
        root.styles(&[("position", "absolute"), ("top", "0px")]);
        root.pixels("width", OVERVIEW);
        let mut viewport = Node::new("div", "diffViewport")?;
        viewport.style("position", "absolute");
        viewport.pixels("width", OVERVIEW);
        root.add(&viewport)?;
        let canvas = |side: Side, right: i64| {
            let mut canvas = Canvas::new(&format!("{} diffOverviewRuler", side.name()), "strict")?;
            canvas.node.style("top", "0px");
            canvas.node.pixels("right", right);
            root.add(&canvas.node)?;
            Ok::<_, Error>(canvas)
        };
        let canvases = [
            canvas(Side::Original, ONE_OVERVIEW)?,
            canvas(Side::Modified, 0)?,
        ];
        Ok(Self {
            root,
            viewport,
            canvases,
        })
    }
}

impl State {
    pub(super) fn side(&mut self, side: Side) -> &mut SideView {
        &mut self.sides[at(side)]
    }

    pub(super) fn pane(&self, side: Side) -> &Pane {
        &self.sides[at(side)].pane
    }

    /// Adds a listener that works on the state.
    pub(super) fn listen<E: JsCast + Clone + 'static>(
        &mut self,
        target: &EventTarget,
        name: &'static str,
        order: Order,
        run: impl Fn(&mut Self, &E) -> Result<(), Error> + 'static,
    ) -> Result<(), Error> {
        let listener = self.listener(target, name, order, run)?;
        self.listeners.push(listener);
        Ok(())
    }

    /// The same for as long as what it gives is kept.
    pub(super) fn listener<E: JsCast + Clone + 'static>(
        &self,
        target: &EventTarget,
        name: &'static str,
        order: Order,
        run: impl Fn(&mut Self, &E) -> Result<(), Error> + 'static,
    ) -> Result<Listener, Error> {
        let itself = Weak::clone(&self.itself);
        let run = Rc::new(run);
        Listener::new(target, name, order, move |event: &E| {
            let (run, event) = (Rc::clone(&run), event.clone());
            act(&itself, move |state| run(state, &event));
        })
    }

    /// Keeps listeners for as long as the viewer is there.
    pub(super) fn keep_listeners(&mut self, listeners: impl IntoIterator<Item = Listener>) {
        self.listeners.extend(listeners);
    }

    fn start(&mut self) -> Result<(), Error> {
        let itself = Weak::clone(&self.itself);
        let resized = Closure::<dyn FnMut(js_sys::Array)>::new(move |entries: js_sys::Array| {
            let entry: ResizeObserverEntry = entries.get(0).unchecked_into();
            let rect = entry.content_rect();
            let size = (rect.width(), rect.height());
            act(&itself, move |state| state.resize(size));
        });
        let observer = ResizeObserver::new(resized.as_ref().unchecked_ref())?;
        observer.observe(&self.root.element);
        self.watcher = Some((observer, resized));
        for side in BOTH {
            let editor = self.side(side).editor.element.clone();
            self.listen(
                &editor,
                "wheel",
                Order::Holding,
                move |state, event: &WheelEvent| state.wheel(side, event),
            )?;
            self.listen(
                &editor,
                "mouseover",
                Order::Usual,
                move |state, _: &web_sys::Event| {
                    state.is_over[at(side)] = true;
                    state.show_bars(side)
                },
            )?;
            self.listen(
                &editor,
                "mouseleave",
                Order::Usual,
                move |state, event: &MouseEvent| {
                    state.is_over[at(side)] = false;
                    state.leave(side, event)?;
                    state.hide_bars_later(side)
                },
            )?;
        }
        let overview = self.overview.root.element.clone();
        self.listen(
            &overview,
            "wheel",
            Order::Holding,
            |state, event: &WheelEvent| state.wheel(Side::Modified, event),
        )?;
        self.listen_to_resizes()?;
        self.listen_to_mouse()?;
        self.listen_to_keys()?;
        self.listen_to_typing()?;
        self.listen_to_sticky()?;
        for side in &mut self.sides {
            side.pane.set_space_color(&self.colors.space);
        }
        self.color();
        self.lay_out_again()?;
        self.compare();
        self.find_swatches()?;
        self.find_links()?;
        self.find_unusual()?;
        self.ask_for_frame()
    }

    fn ask_for_frame(&mut self) -> Result<(), Error> {
        if self.wants_frame && self.frame.is_none() {
            let itself = Weak::clone(&self.itself);
            self.frame = Some(Frame::next(move || {
                act(&itself, |state| {
                    state.frame = None;
                    state.draw()
                });
            })?);
        }
        Ok(())
    }

    pub(super) fn fit(&mut self) -> Result<(), Error> {
        self.resize(room_of(&self.root.element))
    }

    fn resize(&mut self, (width, height): (f64, f64)) -> Result<(), Error> {
        let size = (width.max(SMALLEST), height.max(SMALLEST));
        if self.size != size {
            self.see_width(self.size.0, size.0)?;
            self.size = size;
            self.lay_out_again()?;
            // Monaco waits for a frame before it takes a new size, so this one can be drawn at once.
            self.frame = None;
            self.follow_scrolls()?;
            self.draw()?;
        }
        Ok(())
    }

    /// Gives both texts what they need for the size and the options of now, in the order of the original: what one does
    /// to its rows scrolls the other, before that one changes its own.
    pub(super) fn lay_out_again(&mut self) -> Result<(), Error> {
        let was_side_by_side = self.is_side_by_side;
        self.choose_sides();
        let has_new_sides = was_side_by_side != self.is_side_by_side;
        self.set_text_options()?;
        if has_new_sides && self.aligns_first {
            self.fold()?;
            self.align()?;
            self.size_sides()?;
        } else {
            self.size_sides()?;
            if has_new_sides {
                self.fold()?;
            }
        }
        // Where the original has aligned them already, it does so again now that they have other rows.
        self.align()?;
        if has_new_sides && self.options.wraps && !self.aligns_first {
            self.align()?;
        }
        self.aligns_first |= has_new_sides && self.is_side_by_side;
        self.check_selecting();
        Ok(())
    }

    pub(super) fn overview_element(&self) -> web_sys::HtmlElement {
        self.overview.root.element.clone()
    }

    /// How wide both texts are together.
    pub(super) fn width_for_texts(&self) -> f64 {
        self.size.0 - float(OVERVIEW)
    }

    /// Where the bar between the texts is: `_computeSashLeft`.
    pub(super) fn sash_left(&self) -> f64 {
        let width = self.width_for_texts();
        let middle = (0.5 * width).floor();
        if width <= NARROWEST * 2.0 {
            return middle;
        }
        (self.split.unwrap_or(0.5) * width)
            .floor()
            .clamp(NARROWEST, width - NARROWEST)
    }

    fn choose_sides(&mut self) {
        let is_narrow = self.options.is_inline_when_narrow && self.size.0 <= INLINE_UP_TO;
        self.is_side_by_side = self.options.is_side_by_side && !is_narrow && !self.stays_inline;
        let beside = if self.is_side_by_side {
            " side-by-side"
        } else {
            ""
        };
        self.root
            .class(&format!("monaco-diff-editor has-diff-overview{beside}"));
    }

    fn set_text_options(&mut self) -> Result<(), Error> {
        let is_side_by_side = self.is_side_by_side;
        let wraps = self.options.wraps;
        for side in [Side::Modified, Side::Original] {
            let is_original = side == Side::Original;
            let view = self.side(side);
            view.pane.set_options(PaneOptions {
                wraps: wraps && (is_side_by_side || !is_original),
                has_glyphs: is_side_by_side && is_original,
            });
            // The other is taken along before the zones are after their new rows, and again after that.
            self.follow_scrolls()?;
            self.side(side).place_zones();
            self.follow_scrolls()?;
        }
        let has_sticky_lines = self.options.has_sticky_lines && !self.options.hides_unchanged;
        for side in BOTH {
            let is_seen = is_side_by_side || side == Side::Modified;
            let sticky_lines = if has_sticky_lines && is_seen {
                STICKY_LINES
            } else {
                0
            };
            self.side(side).pane.set_sticky_lines(sticky_lines);
            self.turn_sticky(side, sticky_lines > 0)?;
        }
        self.see_sides_for_unusual()
    }

    /// Gives both texts their places and sizes: `_layoutInfo`.
    pub(super) fn size_sides(&mut self) -> Result<(), Error> {
        let (width, height) = self.size;
        let is_side_by_side = self.is_side_by_side;
        let sash_left = self.sash_left();
        let left = if is_side_by_side {
            sash_left
        } else {
            let sizes = self.pane(Side::Original).sizes();
            // Up to where the signs of its changes end.
            float(sizes.glyphs + sizes.numbers_width).max(5.0)
        };
        let widths = [left, width - left - float(OVERVIEW)];
        for (side, (place, own_width)) in
            BOTH.into_iter().zip([(0.0, widths[0]), (left, widths[1])])
        {
            let banner = self.bannering[at(side)].height();
            let view = self.side(side);
            view.outer.pixels("left", place);
            view.outer.pixels("width", own_width);
            view.pane
                .set_size(whole(own_width).max(0), (whole(height) - banner).max(0));
            self.follow_scrolls()?;
            self.side(side).place_zones();
            self.follow_scrolls()?;
            self.fit_find(side)?;
            self.fit_quick(side)?;
        }
        self.sash.pixels("left", sash_left - 2.0);
        self.sash.pixels("height", height);
        if !is_side_by_side {
            self.sash.element.remove();
        } else if !self.sash.element.is_connected() {
            // It is the last one, over all others. An element this one made can always be added.
            self.root.element.append_child(&self.sash.element).ok();
        }
        self.overview.root.pixels("height", height);
        self.overview.root.pixels("left", width - float(OVERVIEW));
        for canvas in &mut self.overview.canvases {
            canvas.size(ONE_OVERVIEW, height);
        }
        self.wants_overview = true;
        self.wants_frame = true;
        Ok(())
    }

    fn configure(&mut self, options: Options) -> Result<(), Error> {
        let old = std::mem::replace(&mut self.options, options);
        let new = &self.options;
        let compares_again = (old.algorithm, old.ignores_trim_whitespace)
            != (new.algorithm, new.ignores_trim_whitespace)
            || old
                .max_computation_time
                .total_cmp(&new.max_computation_time)
                .is_ne();
        if (old.is_side_by_side, old.is_inline_when_narrow)
            != (new.is_side_by_side, new.is_inline_when_narrow)
        {
            self.stays_inline = false;
        }
        let has_new_look = old.theme != new.theme;
        let folds_changed = old.hides_unchanged != new.hides_unchanged;
        // Monaco notes the options of a text at each change that has to do with an editor, and forgets them at any
        // other. When it finds none, it guesses the width of a tab again, from the text of that time.
        let changes_editors = (old.wraps, &old.font_family) != (new.wraps, &new.font_family);
        if changes_editors && std::mem::take(&mut self.guesses_tabs) {
            for side in &mut self.sides {
                side.pane.guess_tab_size();
            }
        } else if !changes_editors
            && old
                != (Options {
                    theme: old.theme,
                    ..new.clone()
                })
        {
            self.guesses_tabs = true;
        }
        let has_only_new_look = has_new_look
            && old
                == (Options {
                    theme: old.theme,
                    ..new.clone()
                });
        if has_new_look {
            // Monaco draws the deleted lines again when it hears that the original text is no longer colored, or is
            // again. It is told only after a piece, so of a text that takes one piece it hears nothing. Then they keep
            // the classes of the theme before, in the colors of the new one. Kept.
            self.keeps_deleted = has_only_new_look && self.is_colored[at(Side::Original)];
            styles::install(&document()?, self.options.theme)?;
            self.colors = styles::colors(self.options.theme);
            self.is_colored = [false; 2];
            self.color();
            for side in &mut self.sides {
                side.set_theme(self.options.theme);
                let old = side.pane.set_theme(self.options.theme);
                side.pane.set_space_color(&self.colors.space);
                if side.side == Side::Original && !self.is_side_by_side {
                    self.deleted_coloring.get_or_insert(old);
                }
            }
        }
        if has_only_new_look {
            self.wants_frame = true;
            self.wants_overview = true;
            return Ok(());
        }
        if folds_changed {
            if !self.options.hides_unchanged {
                self.folds.hide_all();
            }
            self.fold()?;
        }
        self.lay_out_again()?;
        if compares_again {
            self.compare();
        }
        Ok(())
    }

    /// Puts other texts in the place of the ones shown, as the app does: it takes the old ones away first. So nothing
    /// is left of the last comparison, of what was folded and scrolled, and of the zones the app added.
    fn replace(&mut self, texts: &[String; 2], language: LanguageId) -> Result<(), Error> {
        // The original takes both texts out of the page, with what lies over them.
        for side in &self.sides {
            side.let_go_of_focus();
        }
        for side in BOTH {
            self.forget_quick(side);
        }
        self.close_menu()?;
        self.sign = None;
        let known = self.memory.open(language);
        for (side, text) in self.sides.iter_mut().zip(texts) {
            let coloring = Coloring::new(known, language, self.options.theme);
            side.pane.replace(text, coloring);
            side.forget_reveal();
            side.remove_zones(|_| true);
        }
        for side in BOTH {
            self.stop_hovering(side)?;
            self.hovering[at(side)] = Hovering::default();
            self.close_message(side)?;
            self.bannering[at(side)].banner.see_other_text();
            self.draw_banner(side)?;
            self.linking[at(side)] = Linking::default();
            self.side(side).sticky.forget();
            self.find_blocks(side)?;
        }
        self.diff = None;
        self.aligned = None;
        self.deleted_coloring = None;
        self.folds = Folds::default();
        self.forget_fold_bars();
        self.forget_marking();
        self.cursors = self.cursors_now();
        self.find_in_new_texts()?;
        self.is_colored = [false; 2];
        self.stays_inline = false;
        self.color();
        self.fold()?;
        self.lay_out_again()?;
        self.aligns_first = false;
        self.compare();
        self.find_swatches()?;
        self.find_links()?;
        self.find_unusual()
    }

    // Comparing

    /// Compares the texts in the background.
    fn compare(&mut self) {
        let run = self.comparison.get() + 1;
        self.comparison.set(run);
        self.is_comparing = true;
        let last_run = Rc::clone(&self.comparison);
        let texts = BOTH.map(|side| self.pane(side).text().clone());
        let options = CompareOptions {
            algorithm: self.options.algorithm,
            ignore_trim_whitespace: self.options.ignores_trim_whitespace,
            max_computation_time: self.options.max_computation_time,
        };
        let itself = Weak::clone(&self.itself);
        spawn_local(async move {
            let [original, modified] = &texts;
            // The rest of the app draws first.
            breathe().await;
            let pace = PagePace::new();
            let work = compare_texts(original, modified, options, &pace);
            if let Some(diff) = while_wanted(work, || last_run.get() == run).await {
                act(&itself, move |state| state.take_comparison(run, diff));
            }
        });
    }

    fn take_comparison(&mut self, run: u64, diff: LinesDiff) -> Result<(), Error> {
        if run != self.comparison.get() {
            return Ok(());
        }
        self.is_comparing = false;
        let counts = BOTH.map(|side| self.pane(side).text().count());
        self.folds
            .update(&diff.changes, counts[0], counts[1], FOLDS);
        if !self.options.hides_unchanged {
            self.folds.hide_all();
        }
        let marks = marks_of(&diff.changes);
        self.diff = Some(diff);
        for (side, marks) in self.sides.iter_mut().zip(marks) {
            side.pane.mark(Owner::Changes, marks);
        }
        self.forget_fold_bars();
        self.fold()?;
        self.align()?;
        self.events.push(Event::Compared);
        Ok(())
    }

    // Keeping the same lines at the same height

    pub(super) fn align(&mut self) -> Result<(), Error> {
        self.wants_frame = true;
        self.wants_overview = true;
        let Some(diff) = &self.diff else {
            return Ok(());
        };
        let added = |side: &SideView| {
            let pane = &side.pane;
            let others = side.other_zones();
            let zones = pane.layout().zones().iter();
            let others: Vec<Zone> = zones
                .filter(|zone| others.contains(&zone.id))
                .copied()
                .collect();
            added_heights(pane.rows(), pane.text().count(), &others, ROW_HEIGHT)
        };
        let [original, modified] = &self.sides;
        let alignments = align(
            &diff.changes,
            original.pane.text(),
            added(original),
            added(modified),
            ROW_HEIGHT,
            self.is_side_by_side,
        );
        // How wide those of each change are, and the rows of each deleted line.
        let mut columns = Vec::new();
        let mut rows = HashMap::new();
        if !self.is_side_by_side {
            for change in &diff.changes {
                let size = self.measure_deleted(change);
                columns.push(size.columns);
                rows.extend((change.original.start..).zip(size.rows));
            }
        }
        let rows_of = |line: usize| rows.get(&line).copied().unwrap_or(0);
        let rows_of: Option<&dyn Fn(usize) -> usize> = (!self.is_side_by_side).then_some(&rows_of);
        let zones = zones(&alignments, ROW_HEIGHT, rows_of);
        if self.is_side_by_side && self.aligned.as_ref() == Some(&zones) {
            return Ok(());
        }
        // Those that are drawn from now on have the colors of now. When nothing draws them again after the coloring,
        // the ones that come into view later have them too.
        let keeps_colors = self.keeps_deleted && !self.is_side_by_side;
        self.deleted_coloring = keeps_colors.then(|| self.pane(Side::Original).coloring().clone());
        let half = self.pane(Side::Modified).font().half;
        let made = |zones: &[LineZone]| {
            let made = zones.iter().map(|zone| view_zone(zone, &columns, half));
            made.collect::<Vec<_>>()
        };
        let (original_zones, modified_zones) = (made(&zones.original), made(&zones.modified));
        self.sides[0].remove_zones(|zone| zone.maker == Maker::Changes);
        self.sides[0].add_zones(original_zones)?;
        self.sides[0].place_zones();
        self.follow_scrolls()?;
        // The first whole row in view stays there.
        let anchor = self.top_place();
        self.sides[1].remove_zones(|zone| zone.maker == Maker::Changes);
        self.sides[1].add_zones(modified_zones)?;
        self.sides[1].place_zones();
        self.follow_scrolls()?;
        if let Some((place, distance, before)) = anchor {
            let pane = &self.sides[1].pane;
            if (pane.down().position(), pane.layout().height()) != before {
                let top = self.top_of(Side::Modified, place) + distance;
                self.scroll(Side::Modified, None, Some(top));
                self.follow_scrolls()?;
            }
        }
        self.aligned = Some(zones);
        Ok(())
    }

    pub(super) fn top_of(&self, side: Side, place: Position) -> i64 {
        let pane = self.pane(side);
        let row = pane
            .rows()
            .to_rows(pane.text(), place, BreakSide::Either)
            .line;
        i64::try_from(pane.layout().top(row)).unwrap_or(0)
    }

    /// The first whole row in view on the right, how far the view starts below it, and where that text was scrolled to
    /// and how high it was: `StableEditorScrollState`.
    fn top_place(&self) -> Option<(Position, i64, (i64, usize))> {
        let side = &self.sides[1];
        let position = side.pane.down().position();
        if position == 0 {
            return None;
        }
        let first = side.pane.visible().first_whole;
        let place = Position::new(first, side.pane.rows().first_column(first));
        let place = side.place_in_text(place);
        let distance = position - self.top_of(Side::Modified, place);
        Some((place, distance, (position, side.pane.layout().height())))
    }

    pub(super) fn diff(&self) -> Option<&LinesDiff> {
        self.diff.as_ref()
    }

    pub(super) fn draw_deleted(&self, change: &Change) -> DrawnDeletedLines {
        self.with_deleted(change, draw_deleted_lines)
    }

    pub(super) fn measure_deleted(&self, change: &Change) -> DeletedSize {
        self.with_deleted(change, measure_deleted_lines)
    }

    fn with_deleted<T>(&self, change: &Change, work: impl FnOnce(&DeletedLines<'_>) -> T) -> T {
        let [original, modified] = &self.sides;
        let (original, pane) = (&original.pane, &modified.pane);
        let coloring = self
            .deleted_coloring
            .as_ref()
            .unwrap_or(original.coloring());
        let font = pane.font();
        let widths = CharacterWidths {
            half: font.half,
            full: font.full,
        };
        let deleted: Vec<Range> = change
            .inner
            .iter()
            .flatten()
            .map(|inner| inner.original)
            .collect();
        let tab_size = pane.text().tab_size();
        work(&DeletedLines {
            original: original.text(),
            lines: change.original,
            tokens: &|line| coloring.tokens(original.text(), line),
            breaks: &|line| {
                let column = pane.sizes().wraps_at;
                Breaks::new(
                    original.text().line(line),
                    Vec::new(),
                    tab_size,
                    column,
                    widths,
                )
            },
            deleted: &deleted,
            tab_size,
            row_height: ROW_HEIGHT,
            longest: Some(LONGEST_LINE),
            shows_control_characters: true,
            space_signs: Some(font.space_signs),
        })
    }

    /// Makes what the zones in view show, for those that came into view since the last time.
    fn fill_zones(&mut self, side: Side) -> Result<(), Error> {
        for (id, filling) in self.sides[at(side)].empty_zones() {
            let nodes = self.zone_nodes(filling)?;
            self.side(side).fill_zone(id, nodes)?;
        }
        Ok(())
    }

    fn zone_nodes(&self, filling: Filling) -> Result<ZoneNodes, Error> {
        let slanted = || Node::new("div", "diagonal-fill");
        Ok(match filling {
            Filling::Nothing => ZoneNodes {
                node: slanted()?,
                margin: None,
            },
            Filling::Deleted => ZoneNodes {
                node: slanted()?,
                margin: Some(Node::new("div", "gutter-delete")?),
            },
            Filling::DeletedLines(change) => {
                let class =
                    "view-lines line-delete line-delete-selectable monaco-mouse-cursor-text";
                let mut lines = Node::new("div", class)?;
                self.font.apply(&mut lines);
                let mut margin = Node::new("div", "inline-deleted-margin-view-zone")?;
                self.font.apply(&mut margin);
                // Above the layer of the line numbers, or a press beside a removed line lands on that layer.
                margin.style("z-index", "10");
                let mut signs = String::new();
                let changes = self.diff.as_ref().map(|diff| &diff.changes);
                if let Some(change) = changes.and_then(|changes| changes.get(change)) {
                    let drawn = self.draw_deleted(change);
                    lines.element.set_inner_html(&drawn.html);
                    for row in 0..drawn.rows.len() {
                        signs.push_str(&format!(
                            "<div class=\"delete-sign codicon codicon-diff-remove\" style=\"position:absolute;top:{}px;\
                             width:10px;height:{ROW_HEIGHT}px;right:0;\"></div>",
                            row * ROW_HEIGHT
                        ));
                    }
                }
                signs.push_str(&format!(
                    "<div class=\"{SIGN_CLASS}\" style=\"{}\"></div>",
                    sign_style(false, None)
                ));
                margin.element.set_inner_html(&signs);
                ZoneNodes {
                    node: lines,
                    margin: Some(margin),
                }
            }
        })
    }

    // Colors

    /// Colors both texts in the background.
    fn color(&mut self) {
        self.coloring += 1;
        let run = self.coloring;
        let itself = Weak::clone(&self.itself);
        spawn_local(async move {
            breathe().await;
            loop {
                let Some(inner) = itself.upgrade() else {
                    return;
                };
                let next = Rc::new(Cell::new(None));
                let found = Rc::clone(&next);
                inner.act(move |state| {
                    if state.coloring == run {
                        found.set(state.color_piece(PIECE)?);
                    }
                    Ok(())
                });
                // An editor that is closed meanwhile does not live on through the rest.
                drop(inner);
                match next.get() {
                    None => return,
                    Some(Rest::Frame) => breathe().await,
                    Some(Rest::Turn) => take_turns().await,
                }
            }
        });
    }

    /// Colors for so many milliseconds. Returns how to rest before the next piece, or nothing when all is colored.
    fn color_piece(&mut self, longest: f64) -> Result<Option<Rest>, Error> {
        let start = now();
        let mut waits = false;
        for side in BOTH {
            if self.is_colored[at(side)] {
                continue;
            }
            let pane = &mut self.sides[at(side)].pane;
            let visible = pane.visible();
            let last = pane.rows().row(visible.last).line;
            let first = pane.rows().row(visible.first).line;
            let before = pane.coloring().count();
            if self.is_comparing && before >= last {
                // Nobody sees the rest of the colors yet, and the changes are waited for.
                waits = true;
                continue;
            }
            let mut is_more = true;
            while is_more && now() - start < longest {
                is_more = pane.color_next();
            }
            let is_seen = before < last && pane.coloring().count() >= first;
            if is_seen || !is_more {
                pane.touch();
                self.wants_frame = true;
                self.mark_unusual(side);
            }
            if is_more {
                self.keeps_deleted &= side == Side::Modified;
                // While it is scrolled the frames have the time first.
                let is_moving = self.frame.is_some() || start - self.drawn_at < MOVING;
                return Ok(Some(if is_moving { Rest::Frame } else { Rest::Turn }));
            }
            self.note_colored(side)?;
        }
        Ok(waits.then_some(Rest::Frame))
    }

    fn note_colored(&mut self, side: Side) -> Result<(), Error> {
        self.is_colored[at(side)] = true;
        // They are known from now on.
        self.mark_brackets(side);
        self.events.push(Event::Colored(side));
        if side == Side::Original
            && !std::mem::take(&mut self.keeps_deleted)
            && !self.is_side_by_side
        {
            // The deleted lines are drawn from it.
            self.align()?;
        }
        Ok(())
    }

    /// Colors what is left of a text without a pause.
    pub(super) fn color_now(&mut self, side: Side) -> Result<(), Error> {
        if self.is_colored[at(side)] {
            return Ok(());
        }
        let pane = &mut self.side(side).pane;
        while pane.color_next() {}
        pane.touch();
        self.wants_frame = true;
        self.mark_unusual(side);
        self.note_colored(side)
    }

    /// Puts a square before each color a text names.
    fn find_swatches(&mut self) -> Result<(), Error> {
        let itself = Weak::clone(&self.itself);
        self.swatching = Some(Timer::after(0, move || act(&itself, Self::show_swatches))?);
        Ok(())
    }

    fn show_swatches(&mut self) -> Result<(), Error> {
        let mut has_new = false;
        for side in &mut self.sides {
            let found = swatches(side.pane.text(), side.pane.coloring().language().name());
            styles::add_swatches(found.iter().map(|swatch| swatch.color.as_str()))?;
            let mut injections = Injections::new();
            for Swatch { place, color } in found {
                injections.entry(place.line).or_default().push(Injected {
                    offset: place.column - 1,
                    text: [0xA0].into(),
                    class: format!(
                        "{} colorpicker-color-decoration",
                        styles::swatch_class(&color)
                    )
                    .into(),
                    affects_letter_spacing: true,
                    width: Some(SWATCH_WIDTH * f64::from(FONT_SIZE)),
                });
            }
            if !injections.is_empty() {
                let names = [("Width", "0.8em"), ("Margin", "0.2em")];
                for (name, value) in names {
                    let name = format!("--vscode-colorPicker-colorDecorator{name}");
                    side.editor.element.style().set_property(&name, value)?;
                }
            }
            has_new |= side.pane.inject(Owner::Swatches, injections);
            side.place_zones();
        }
        if has_new {
            self.align()?;
        }
        Ok(())
    }

    // Drawing

    /// Draws at once what waits for a frame: `_flushAccumulatedAndRenderNow`.
    pub(super) fn draw_now(&mut self) -> Result<(), Error> {
        if self.wants_frame {
            self.frame = None;
            self.draw()?;
        }
        Ok(())
    }

    pub(super) fn draw(&mut self) -> Result<(), Error> {
        let mut widths_are_open = false;
        // A place across is only known once its row is there, so scrolling to it can need a second time.
        for _ in 0..2 {
            for side in [Side::Modified, Side::Original] {
                self.fill_zones(side)?;
                let drawn = self.sides[at(side)].draw(&self.colors)?;
                widths_are_open |= drawn.widths_are_open;
                if drawn.has_new_size {
                    self.show_bars(side)?;
                    self.bring_find_zone_later(side)?;
                }
            }
            // A row that is wider than all before can move the view, and then another zone can be in it.
            let is_whole = self.sides.iter().all(|side| side.empty_zones().is_empty());
            if !self.follow_scrolls()? && is_whole {
                break;
            }
        }
        for side in BOTH {
            self.place_message(side)?;
        }
        self.wants_frame = false;
        self.drawn_at = now();
        if self.widths.is_none() && widths_are_open {
            let itself = Weak::clone(&self.itself);
            self.widths = Some(Timer::after(WIDTHS_WAIT, move || {
                act(&itself, |state| {
                    state.widths = None;
                    for side in &mut state.sides {
                        side.read_widths(true);
                    }
                    state.wants_frame = true;
                    Ok(())
                });
            })?);
        } else if !widths_are_open {
            self.widths = None;
        }
        self.draw_overview();
        Ok(())
    }

    fn draw_overview(&mut self) {
        let down = self.pane(Side::Modified).down();
        let bar = Bar::beside(down, whole(self.size.1));
        self.overview.viewport.pixels("top", bar.slider_at);
        self.overview.viewport.pixels("height", bar.slider);
        if !std::mem::take(&mut self.wants_overview) {
            return;
        }
        let changes = self.diff.as_ref().map_or(&[][..], |diff| &diff.changes);
        let colors = [&self.colors.removed, &self.colors.inserted];
        for (index, canvas) in self.overview.canvases.iter().enumerate() {
            let pane = &self.sides[index].pane;
            let row_of = |line: usize| {
                let place = Position::new(line, 1);
                pane.rows()
                    .to_rows(pane.text(), place, BreakSide::Either)
                    .line
            };
            let ranges = changes
                .iter()
                .map(|change| [change.original, change.modified][index]);
            let ranges = ranges.filter(|range| !range.is_empty());
            let rows: Vec<_> = ranges
                .map(|range| (row_of(range.start), row_of(range.end)))
                .collect();
            let ruler = Ruler {
                layout: pane.layout(),
                content: pane.down().content(),
                height: canvas.height,
                ratio: canvas.ratio,
            };
            canvas.clear();
            canvas.fill(colors[index], &ruler.changes(&rows), 0.0, canvas.width);
        }
    }

    // Scrolling

    /// Scrolls one text. [`State::follow_scrolls`] takes the other along.
    pub(super) fn scroll(&mut self, side: Side, across: Option<i64>, down: Option<i64>) {
        let pane = &mut self.side(side).pane;
        if let Some(position) = across {
            pane.scroll_across(position);
        }
        if let Some(position) = down {
            pane.scroll_down(position);
        }
    }

    /// Finds what moved, whoever moved it, and takes the other text along. A text that became shorter moves too.
    /// Returns whether anything did.
    pub(super) fn follow_scrolls(&mut self) -> Result<bool, Error> {
        let mut has_moved = false;
        let before = self.seen;
        // Where one of the two ends earlier, the other has to come back to that.
        for _ in 0..4 {
            let mut is_moving = false;
            for side in [Side::Modified, Side::Original] {
                let position = self.pane(side).scroll_position();
                let before = std::mem::replace(&mut self.seen[at(side)], position);
                if before == position {
                    continue;
                }
                is_moving = true;
                self.events.push(Event::Scrolled(side));
                self.stop_hovering(side)?;
                self.forget_link(side);
                self.show_bars(side)?;
                let other = &mut self.sides[at(side.other())].pane;
                if before.0 != position.0 && other.scroll_across(position.0) {
                    self.seen[at(side.other())].0 = other.across().position();
                    self.events.push(Event::Scrolled(side.other()));
                    self.stop_hovering(side.other())?;
                    self.forget_link(side.other());
                    self.show_bars(side.other())?;
                }
                let other = &mut self.sides[at(side.other())].pane;
                if before.1 != position.1 && other.down().position() != position.1 {
                    other.scroll_down(position.1);
                }
            }
            if !is_moving {
                break;
            }
            has_moved = true;
        }
        self.wants_frame |= has_moved;
        for side in [Side::Modified, Side::Original] {
            let (old, new) = (before[at(side)], self.seen[at(side)]);
            if old.1 != new.1 {
                self.bring_find_zone(side, None)?;
            } else if old.0 != new.0 {
                self.bring_find_zone_later(side)?;
            }
        }
        Ok(has_moved)
    }

    fn wheel(&mut self, side: Side, event: &WheelEvent) -> Result<(), Error> {
        if event.default_prevented() {
            return Ok(());
        }
        let wheel = wheel_of(event);
        event.prevent_default();
        event.stop_propagation();
        let (across, down) = wheel.distances(self.platform == Platform::Mac);
        let pane = self.pane(side);
        let to = |axis: Axis, distance: i64| {
            (distance != 0).then(|| axis.valid(axis.position() + distance))
        };
        self.scroll(side, to(pane.across(), across), to(pane.down(), down));
        Ok(())
    }

    /// Tells the app of texts that have another size now.
    fn follow_sizes(&mut self) {
        for side in BOTH {
            let sizes = self.pane(side).sizes();
            if std::mem::replace(&mut self.seen_sizes[at(side)], sizes) != sizes {
                self.events.push(Event::Resized(side));
            }
        }
    }

    pub(super) fn show_bars(&mut self, side: Side) -> Result<(), Error> {
        let view = self.side(side);
        view.across.want(true)?;
        view.down.want(true)?;
        self.hide_bars_later(side)
    }

    pub(super) fn hide_bars_later(&mut self, side: Side) -> Result<(), Error> {
        let itself = Weak::clone(&self.itself);
        self.hiding[at(side)] = Some(Timer::after(BAR_WAIT, move || {
            act(&itself, move |state| {
                let view = &mut state.sides[at(side)];
                if !state.is_over[at(side)] && !view.across.is_dragged() && !view.down.is_dragged()
                {
                    view.across.want(false)?;
                    view.down.want(false)?;
                }
                Ok(())
            });
        })?);
        Ok(())
    }
}

/// A zone of the comparison. `columns` says how wide the deleted lines of each change are, and `half` a character.
fn view_zone(zone: &LineZone, columns: &[usize], half: f64) -> ViewZone {
    let mut view_zone = ViewZone::of_changes(zone.after, zone.height, zone.filling);
    if let Filling::DeletedLines(change) = zone.filling {
        // The browser selects in the deleted lines.
        view_zone.takes_press = false;
        let columns = columns.get(change).copied().unwrap_or(0);
        view_zone.min_width = usize::try_from(whole(as_float(columns + 4) * half)).unwrap_or(0);
    }
    view_zone
}

/// How the changes are marked in the original and in the changed text: `diffEditorDecorations.js`.
fn marks_of(changes: &[Change]) -> [Vec<Decoration>; 2] {
    let kinds = [("delete", "remove"), ("insert", "insert")];
    let looks = kinds.map(|(kind, sign)| {
        let class = |text: String| Some(Rc::from(text));
        let line = Look {
            class: class(format!("line-{kind}")),
            margin_class: class(format!("gutter-{kind}")),
            sign_class: class(format!("{kind}-sign codicon codicon-diff-{sign}")),
            is_whole_line: true,
            ..Look::default()
        };
        let whole = Look {
            class: class(format!("char-{kind}")),
            is_whole_line: true,
            ..Look::default()
        };
        let piece = Look {
            class: class(format!("char-{kind}")),
            fills_break: true,
            ..Look::default()
        };
        let empty = Look {
            class: class(format!("char-{kind} diff-range-empty")),
            ..Look::default()
        };
        [line, whole, piece, empty].map(Rc::new)
    });
    let mut marks = [Vec::new(), Vec::new()];
    for change in changes {
        let lines = [change.original, change.modified];
        for index in 0..2 {
            let mut add = |range: Range, look: usize| {
                marks[index].push(Decoration {
                    range,
                    look: Rc::clone(&looks[index][look]),
                });
            };
            let range = lines[index];
            if range.is_empty() {
                continue;
            }
            let all = Range::new(
                Position::new(range.start, 1),
                Position::new(range.end - 1, usize::MAX),
            );
            add(all, 0);
            if lines[1 - index].is_empty() {
                add(all, 1);
                continue;
            }
            for inner in change.inner.iter().flatten() {
                let piece = [inner.original, inner.modified][index];
                // Those that start past the lines of the change are not shown.
                if range.contains(piece.start.line) {
                    add(piece, if piece.is_empty() { 3 } else { 2 });
                }
            }
        }
    }
    marks
}
