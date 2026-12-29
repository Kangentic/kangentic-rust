//! The drag in progress: what is held, where every target is, and what the lists look like meanwhile.
//!
//! While an item is held, the engine writes the transforms of the list items and of the overlay straight
//! to their elements. No screen is drawn again for a pointer move.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use indexmap::{IndexMap, IndexSet};
use kangentic_page::faults::Faults;
use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlElement, Node};

use super::collision::{Collision, CollisionInput, DragId, Target};
use super::dom::{self, Every, Listener, PlaceWatch, Resizes, SizeWatch};
use super::geometry::{MoveStyle, Point, Rect, scaled_transform_text, transform_text};
use super::items::Items;
use super::keyboard::{Arrow, KeyboardInput, ListPlace, step_to};
use super::scrolling::{AutoScroll, Intent, KeyStep, Scroller, edge_scroll, follow_with_scroll};
use super::sorting::{Direction, displacement};
use super::source::Source;
use super::{DragEvent, DragItemOptions, Held, ModifierInput, Over, Place};

/// How a list item slides to a new place.
const SLIDE: &str = "transform 200ms ease";

/// How many items get their transition in one frame. A board of 100 cards would take a third of a frame.
const TRANSITIONS_A_FRAME: usize = 12;

/// Draws one component again.
pub(crate) type Redraw = Arc<dyn Fn() + Send + Sync>;

/// A drag source, a drop target, or both.
pub(crate) struct Item {
    /// The component that registered it. A card that changes columns is a new component with an old id.
    pub key: usize,
    pub kind: Option<&'static str>,
    pub node: Option<Element>,
    pub handle: Option<Element>,
    pub can_drag: bool,
    pub can_drop: bool,
    pub list: Option<usize>,
    pub move_style: MoveStyle,
    /// The drawing of the screen it came with.
    drawing: usize,
    /// The transform the engine wrote last. `None` when the element has the one it was drawn with.
    written: Option<String>,
    /// Whether it has to slide to a new place, and whether its element says so yet.
    slides: bool,
    slides_written: bool,
    redraw: Redraw,
}

impl Item {
    pub fn new(key: usize, options: &DragItemOptions, list: Option<usize>, redraw: Redraw) -> Self {
        Self {
            key,
            kind: options.kind,
            node: None,
            handle: None,
            can_drag: options.can_drag,
            can_drop: options.can_drop,
            list: list.filter(|_| options.is_sorted),
            move_style: options.move_style,
            drawing: 0,
            written: None,
            slides: false,
            slides_written: false,
            redraw,
        }
    }
}

impl Item {
    /// The browser has its element now, or the one it is pressed at.
    pub fn mount(&mut self, element: Option<&Element>, is_node: bool, is_handle: bool) {
        if is_node {
            self.node = element.cloned();
        }
        if is_handle {
            self.handle = element.cloned();
        }
    }

    /// The same component, drawn again.
    fn update(&mut self, now: Item) {
        self.kind = now.kind;
        self.can_drag = now.can_drag;
        self.can_drop = now.can_drop;
        self.list = now.list;
        self.move_style = now.move_style;
    }

    /// `None` puts the item back as its screen draws it.
    fn write_transform(&mut self, text: Option<String>) {
        if self.written == text {
            return;
        }
        self.write_transition();
        if let Some(node) = &self.node {
            let resting = self.move_style.at_rest();
            dom::set_style(node, "transform", text.as_deref().or(resting.as_deref()));
        }
        self.written = text;
    }

    fn write_transition(&mut self) {
        if let (true, Some(node)) = (self.slides != self.slides_written, &self.node) {
            let text = self.slides.then_some(SLIDE);
            dom::set_style(
                node,
                "transition",
                text.or(self.move_style.transition_at_rest()),
            );
        }
        self.slides_written = self.slides;
    }
}

pub(crate) struct List {
    pub direction: Direction,
    pub items: Rc<Vec<DragId>>,
}

impl List {
    fn position(&self, id: &str) -> Option<usize> {
        self.items.iter().position(|item| **item == *id)
    }
}

/// A list the held item is in, while it is over an item of the same list.
struct Layout {
    direction: Direction,
    places: HashMap<DragId, usize>,
    rects: Vec<Option<Rect>>,
    active: usize,
    over: usize,
}

struct Measured {
    rect: Rect,
    /// Its place in `Run::scrolled`.
    group: usize,
}

/// Targets with the same parent scroll together.
#[derive(Clone)]
struct ScrollGroup {
    parent: Option<Node>,
    scrollers: Vec<Element>,
    at_measure: Point,
}

impl ScrollGroup {
    fn around(element: &Element, parent: Option<Node>) -> Self {
        let scrollers = dom::scrollers_of(element);
        Self {
            parent,
            at_measure: total_offset(&scrollers),
            scrollers,
        }
    }

    /// How far its lists scrolled the targets since they were measured.
    fn moved(&self) -> Point {
        self.at_measure - total_offset(&self.scrollers)
    }
}

/// The element around the held item, for a modifier. Like the original it is read again when it has another size, or when
/// something came into or left the page around it. In between, its box only goes along with what scrolls.
struct Around {
    element: Element,
    rect: Rect,
    scrolled: ScrollGroup,
    is_old: Rc<Cell<bool>>,
    _sizes: Option<Resizes>,
}

impl Around {
    fn new(element: Element) -> Self {
        let is_old = Rc::new(Cell::new(false));
        let resized = is_old.clone();
        let sizes = Resizes::new(move |_| resized.set(true));
        if let Some(sizes) = &sizes {
            sizes.watch(&element);
        }
        Self {
            rect: dom::drawn_rect(&element),
            scrolled: ScrollGroup::around(&element, None),
            element,
            is_old,
            _sizes: sizes,
        }
    }

    fn rect_now(&mut self) -> Rect {
        if self.is_old.replace(false) {
            self.rect = dom::drawn_rect(&self.element);
            self.scrolled = ScrollGroup::around(&self.element, None);
        }
        self.rect.moved(self.scrolled.moved())
    }
}

pub(crate) struct Run {
    pub id: DragId,
    /// What the area shows of it under the pointer has the same one.
    pub serial: usize,
    pub keyboard: bool,
    /// Where the pointer went down. The corner for a keyboard drag.
    start: Point,
    /// How far the pointer or the keys have taken the item.
    translate: Point,
    /// The same after the screen's modifier.
    pub modified: Point,
    /// The same with what its lists scrolled since the start.
    adjusted: Point,
    /// Where the item itself is drawn when it has no overlay.
    applied: Point,
    /// The dragged item, or its overlay, where it was picked up.
    pub dragged: Rect,
    /// Whether the screen has been drawn for the drag.
    is_drawn: bool,
    source: Source,
    source_watch: Option<PlaceWatch>,
    /// Only a modifier asks for it.
    around: Option<Around>,
    measured: IndexMap<DragId, Measured>,
    scrolled: Vec<ScrollGroup>,
    scrollers: Vec<Element>,
    scrollers_of: Option<Node>,
    scroll_at_start: Option<Point>,
    over: Option<DragId>,
    /// The target it is over, as it was read when the item came over it. A screen is told that one until the item is over another.
    over_seen: Option<(Rect, ScrollGroup)>,
    collisions: Vec<Collision>,
    intent: Intent,
    keyboard_reference: Option<Point>,
    pub listeners: Vec<Listener>,
    /// The ones that stay for a moment after the drop.
    pub late_listeners: Vec<Listener>,
    pub scroll_listeners: Vec<Listener>,
    pub sizes: Option<SizeWatch>,
    pub overlay_size: Option<Resizes>,
    /// Where the overlay is drawn before its transform.
    overlay_place: Rect,
    /// The element that takes the keyboard back after a keyboard drag.
    pub focused: Option<Element>,
    /// What has the keyboard in the item while a list around it is drawn anew.
    held_focus: Option<HtmlElement>,
    /// Scrolls the list whose edge the pointer is at, and what that was decided on.
    edge: Option<Every>,
    edge_asked: Option<(Point, Intent)>,
}

/// A list's items, and the place each one was sliding to.
type SlidingList = (Rc<Vec<DragId>>, HashMap<DragId, usize>);

/// What the lists looked like when a drag ended.
pub(crate) struct Ended {
    pub id: DragId,
    pub serial: usize,
    pub focused: Option<Element>,
    /// What had the keyboard in the item when it was let go.
    pub held_focus: Option<HtmlElement>,
    lists: HashMap<usize, SlidingList>,
    rects: HashMap<DragId, Rect>,
    /// The transforms that [`Engine::finish`] took away.
    transforms: Vec<(DragId, String)>,
}

pub(crate) struct Pressed {
    pub id: DragId,
    pub start: Point,
    pub listeners: Vec<Listener>,
    pub late_listeners: Vec<Listener>,
}

#[derive(Default)]
pub(crate) struct Engine {
    faults: Faults,
    pub items: Items,
    /// Items whose id another component took. They may still get another id themselves.
    displaced: HashMap<usize, (DragId, Item)>,
    /// How many times the screen was drawn with new items in it.
    drawing: usize,
    is_drawing: bool,
    targets_changed: bool,
    pub lists: HashMap<usize, List>,
    pub overlay: Option<Element>,
    pub pressed: Option<Pressed>,
    pub run: Option<Run>,
    pub ended: Option<Ended>,
    last_key: usize,
}

/// What changed with a move.
pub(crate) struct News {
    pub moved: Option<DragEvent>,
    pub over: Option<DragEvent>,
    /// The lists the item scrolls with are other ones now.
    pub other_scrollers: bool,
}

impl Engine {
    pub fn new(faults: Faults) -> Self {
        Self {
            faults,
            ..Self::default()
        }
    }

    pub fn next_key(&mut self) -> usize {
        self.last_key += 1;
        self.last_key
    }

    /// True when a held item has other targets now, and they have to be measured.
    pub fn register(&mut self, id: &DragId, mut item: Item) -> bool {
        let key = item.key;
        item.drawing = self.drawing;
        if let Some((_, known)) = self
            .displaced
            .get_mut(&key)
            .filter(|(known, _)| known == id)
        {
            // The original takes an id back only from a component that comes anew.
            known.update(item);
            return false;
        }
        // The same component under another id: its element stays.
        let before = self
            .items
            .id_of(key)
            .filter(|known| *known != id)
            .cloned()
            .and_then(|known| self.items.remove(&known))
            .or_else(|| Some(self.displaced.remove(&key)?.1));
        let mut changed = true;
        match self.items.get_mut(id) {
            Some(known) if known.key == key => {
                changed = known.can_drop != item.can_drop;
                known.update(item);
            }
            _ => {
                let item = match before {
                    Some(before) => Item {
                        node: before.node,
                        handle: before.handle,
                        written: before.written,
                        slides: before.slides,
                        slides_written: before.slides_written,
                        ..item
                    },
                    None => item,
                };
                // Taken out first, so the new one is the last, as in the original.
                if let Some(other) = self.items.remove(id) {
                    self.displaced.insert(other.key, (id.clone(), other));
                }
                self.items.insert(id.clone(), item);
                self.is_drawing = true;
            }
        }
        changed &= self.run.is_some();
        self.targets_changed |= changed;
        changed
    }

    /// Whether an item came since the last [`Self::end_drawing`].
    pub fn is_drawing(&self) -> bool {
        self.is_drawing
    }

    /// The items that came since the last call are all of one drawing.
    pub fn end_drawing(&mut self) {
        self.is_drawing = false;
        self.drawing += 1;
    }

    /// True when a held item lost a target with it.
    pub fn unregister(&mut self, key: usize) -> bool {
        self.displaced.remove(&key);
        let Some(id) = self.items.id_of(key).cloned() else {
            return false;
        };
        self.items.remove(&id);
        let run = self.run.as_mut();
        run.is_some_and(|run| run.measured.shift_remove(&id).is_some())
    }

    pub fn take_targets_changed(&mut self) -> bool {
        std::mem::take(&mut self.targets_changed)
    }

    pub fn item_of(&mut self, key: usize) -> Option<&mut Item> {
        let displaced = self.displaced.get_mut(&key).map(|(_, item)| item);
        displaced.or_else(|| self.items.of_component(key))
    }

    pub fn holds(&self, id: &DragId) -> bool {
        self.run.as_ref().is_some_and(|run| run.id == *id)
    }

    pub fn is_over(&self, id: &DragId) -> bool {
        self.run
            .as_ref()
            .is_some_and(|run| run.over.as_ref() == Some(id))
    }

    /// Draws the items again whose own answer to [`Self::holds`] or [`Self::is_over`] changed.
    pub fn redraw(&self, ids: [Option<&DragId>; 2]) {
        for item in ids
            .into_iter()
            .flatten()
            .filter_map(|id| self.items.get(id))
        {
            (item.redraw)();
        }
    }

    /// Picks `id` up. The targets are measured once the screen is drawn for the drag. `None` when its element is gone.
    pub fn begin(&mut self, id: &DragId, start: Point, keyboard: bool) -> Option<&mut Run> {
        let item = self.items.get(id)?;
        let node = item.node.as_ref()?;
        let rect = dom::resting_rect(node, &self.faults);
        self.run = Some(Run::new(id.clone(), keyboard, start, rect));
        self.ended = None;
        self.overlay = None;
        self.plan_transitions();
        self.redraw([Some(id), None]);
        self.run.as_mut()
    }

    fn source_node(&self) -> Option<Element> {
        let node = self.items.get(&self.run.as_ref()?.id)?.node.clone()?;
        // One that left the page keeps its last reading.
        node.is_connected().then_some(node)
    }

    /// True the first time it is asked in a drag.
    pub fn is_first_drawing(&mut self) -> bool {
        let run = self.run.as_mut();
        run.is_some_and(|run| !std::mem::replace(&mut run.is_drawn, true))
    }

    /// Reads where the held item itself is, once the screen is drawn for the drag.
    ///
    /// When the start of the drag moved it in the page, its first scroller goes along once, also with [`AutoScroll::off`].
    /// That is `useLayoutShiftScrollCompensation` of the original.
    pub fn source_drawn(&mut self) {
        let Some((node, run)) = self.source_node().zip(self.run.as_mut()) else {
            return;
        };
        let scrollers = dom::scrollers_of(&node);
        let mut rect = dom::resting_rect(&node, &self.faults);
        let shift = run.source.shift_to(rect);
        if let Some(scroller) = scrollers.first().filter(|_| shift != Point::default()) {
            dom::scroll_by(scroller, shift);
            rect = dom::resting_rect(&node, &self.faults);
        }
        run.source.drawn(rect);
        run.scrollers = scrollers;
        run.scrollers_of = node.parent_node();
        match &self.overlay {
            None => run.dragged = rect,
            Some(overlay) => run.place_overlay(overlay),
        }
    }

    /// Where the overlay has to be drawn: where the held item itself was first read.
    pub fn overlay_place(&self) -> Option<Rect> {
        self.run.as_ref().map(|run| run.source.first())
    }

    /// Reads it again. True when that is news.
    pub fn read_source(&mut self) -> bool {
        let node = self.source_node();
        let rect = node.map(|node| dom::resting_rect(&node, &self.faults));
        let (Some(rect), Some(run)) = (rect, self.run.as_mut()) else {
            return false;
        };
        run.read_around_again();
        let is_news = run.source.read(rect);
        if self.overlay.is_none() {
            run.dragged = rect;
        }
        is_news
    }

    /// The held item's element, when nothing watches that one yet.
    pub fn unwatched_source(&self) -> Option<Element> {
        let watched = self.run.as_ref()?.source_watch.as_ref();
        self.source_node()
            .filter(|node| watched.is_none_or(|watch| !watch.is_of(node)))
    }

    pub fn keep_source_watch(&mut self, watch: PlaceWatch) {
        if let Some(run) = self.run.as_mut() {
            run.source_watch = Some(watch);
        }
    }

    /// How far the page moved an item without an overlay since it was picked up. The rest counts from where it is now.
    fn shift(&self, run: &Run) -> Point {
        if self.overlay.is_some() {
            Point::default()
        } else {
            run.source.shift()
        }
    }

    /// Reads where every target is.
    pub fn measure(&mut self) {
        let order = self.target_order();
        let Some(run) = self.run.as_mut() else {
            return;
        };
        self.targets_changed = false;
        run.read_around_again();
        run.measured.clear();
        run.scrolled.clear();
        for (id, item) in order.iter().filter_map(|place| self.items.at(*place)) {
            if let (true, Some(node)) = (item.can_drop, &item.node) {
                run.measured.insert(
                    id.clone(),
                    read_place(&mut run.scrolled, 0, node, &self.faults),
                );
            }
        }
    }

    /// The items in the order the original knows them. An item inside another one that came with the same
    /// drawing is before it. That decides between two targets that are equally near.
    fn target_order(&self) -> Vec<usize> {
        let mut order = Vec::new();
        let mut around: Vec<(usize, &Item)> = Vec::new();
        for (place, item) in self.items.places() {
            let is_inside = |outer: &Item| {
                outer.drawing == item.drawing
                    && matches!((&outer.node, &item.node), (Some(outer), Some(inner)) if outer.contains(Some(inner)))
            };
            while let Some((outer, _)) = around.pop_if(|(_, outer)| !is_inside(outer)) {
                order.push(outer);
            }
            around.push((place, item));
        }
        order.extend(around.into_iter().rev().map(|(place, _)| place));
        order
    }

    /// Reads where the targets with these elements are, and those after them in their lists, each one once. The others stay
    /// as they were read before.
    pub fn measure_from(&mut self, elements: &[Element]) {
        let changed = js_sys::Set::new(&wasm_bindgen::JsValue::UNDEFINED);
        for element in elements {
            changed.add(element);
        }
        let has_changed = |node: &Element| changed.has(node);
        let items = self.items.iter();
        let items: Vec<(&DragId, &Item)> = items
            .filter(|(_, item)| item.node.as_ref().is_some_and(has_changed))
            .collect();
        let mut ids: IndexSet<&DragId> = items.iter().map(|(id, _)| *id).collect();
        let lists: HashSet<usize> = items.iter().filter_map(|(_, item)| item.list).collect();
        for list in lists.iter().filter_map(|list| self.lists.get(list)) {
            let first = list.items.iter().position(|id| ids.contains(id));
            ids.extend(list.items.iter().skip(first.unwrap_or(list.items.len())));
        }
        // Groups of their own, because the lists may have scrolled since the others were read.
        let since = self.run.as_ref().map_or(0, |run| run.scrolled.len());
        for id in ids {
            let node = self.items.get(id).and_then(|item| item.node.as_ref());
            if let (Some(run), Some(node)) = (self.run.as_mut(), node)
                && let Some(measured) = run.measured.get_mut(id)
            {
                *measured = read_place(&mut run.scrolled, since, node, &self.faults);
            }
        }
    }

    /// The overlay's content has another size now. True when that is news.
    pub fn resize_dragged(&mut self, content: &Element) -> bool {
        let size = dom::drawn_rect(content);
        self.run.as_mut().is_some_and(|run| run.resize(size))
    }

    /// A pointer move, or a step of the keys.
    pub fn move_to(&mut self, point: Point) {
        if let Some(run) = self.run.as_mut() {
            let translate = point - run.start;
            run.intent.note(run.translate, translate);
            run.translate = translate;
        }
    }

    /// How far the item would go with nothing that holds it back.
    pub fn wanted(&self) -> Option<Point> {
        let run = self.run.as_ref()?;
        Some(run.translate - self.shift(run))
    }

    pub fn ask_modifier(&mut self, by: Point) -> Option<ModifierInput> {
        let run = self.run.as_mut()?;
        let node = self.items.get(&run.id).and_then(|item| item.node.as_ref());
        let parent = node.and_then(|node| node.parent_element());
        if run.around.as_ref().map(|around| &around.element) != parent.as_ref() {
            run.around = parent.map(Around::new);
        }
        let window = dom::window_rect();
        Some(ModifierInput {
            by,
            active: run.id.clone(),
            dragged: run.dragged,
            container: run.around.as_mut().map(Around::rect_now),
            scrollers: dom::seen_rects(&run.scrollers, window),
            window,
        })
    }

    pub fn ask_collision(&mut self, modified: Point) -> Option<CollisionInput> {
        let run = self.run.as_mut()?;
        run.modified = modified;
        Some(CollisionInput {
            active: run.id.clone(),
            dragged: run.dragged.moved(modified),
            targets: run.targets(),
            pointer: (!run.keyboard).then(|| run.start + run.translate),
        })
    }

    /// Takes the collision rule's answer, and says what is new.
    pub fn take(&mut self, collisions: Vec<Collision>) -> Option<News> {
        let over_before = self.run.as_ref()?.over.clone();
        let node = self.over_node(over_before.as_ref());
        let run = self.run.as_mut()?;
        let parent = node.as_ref().and_then(|node| node.parent_node());
        let other_scrollers = run.scrollers_of != parent || run.scrollers_of.is_none();
        if let (true, Some(node)) = (other_scrollers, &node) {
            run.scrollers = dom::scrollers_of(node);
            run.scrollers_of = parent;
        }
        let offset = total_offset(&run.scrollers);
        let at_start = *run.scroll_at_start.get_or_insert(offset);
        // The original sums the offsets of whichever lists the item is over, and compares that with the
        // sum where the drag began. So over another column this is off by how far each is scrolled.
        let adjusted = run.modified + (offset - at_start);
        let has_moved = adjusted != run.adjusted;
        run.adjusted = adjusted;
        run.applied = run.modified + run.source.scrolled(offset);
        let over_now = collisions.first().map(|collision| collision.id.clone());
        run.collisions = collisions;
        let moved = if has_moved { self.event() } else { None };
        let over = if over_now == over_before {
            None
        } else {
            let run = self.run.as_mut()?;
            let target = over_now.as_ref().and_then(|id| run.measured.get(id));
            run.source.came_over(target.map(|target| target.rect));
            run.over_seen = target
                .and_then(|target| Some((target.rect, run.scrolled.get(target.group)?.clone())));
            run.over.clone_from(&over_now);
            self.redraw([over_before.as_ref(), over_now.as_ref()]);
            self.event()
        };
        Some(News {
            moved,
            over,
            other_scrollers,
        })
    }

    fn over_node(&self, over: Option<&DragId>) -> Option<Element> {
        let run = self.run.as_ref()?;
        let node_of = |id: &DragId| self.items.get(id).and_then(|item| item.node.clone());
        over.and_then(node_of).or_else(|| node_of(&run.id))
    }

    /// What a screen is told now.
    pub fn event(&self) -> Option<DragEvent> {
        let run = self.run.as_ref()?;
        let over = run.over.as_ref().and_then(|id| {
            let (rect, group) = run.over_seen.as_ref()?;
            Some(Over {
                id: id.clone(),
                kind: self.items.get(id)?.kind,
                rect: rect.moved(group.moved()),
                place: self.place(id),
            })
        });
        Some(DragEvent {
            active: Held {
                id: run.id.clone(),
                // An item that is gone, or has another id now, says no more what it is.
                kind: self.items.get(&run.id).and_then(|item| item.kind),
                picked_up: run.dragged,
                now: run.dragged.moved(run.modified),
            },
            over,
            collisions: run.collisions.clone(),
            by: run.adjusted,
        })
    }

    fn place(&self, id: &DragId) -> Option<Place> {
        let list = self.lists.get(&self.items.get(id)?.list?)?;
        Some(Place {
            index: list.position(id)?,
            total: list.items.len(),
        })
    }

    pub fn scrollers(&self) -> Vec<Element> {
        self.run
            .as_ref()
            .map(|run| run.scrollers.clone())
            .unwrap_or_default()
    }

    /// The overlay is on the page. From here on it is what collides.
    pub fn show_overlay(&mut self, overlay: Option<Element>, sizes: Option<Resizes>) {
        // The item may have been let go before its overlay was drawn.
        if let (Some(run), Some(overlay)) = (self.run.as_mut(), &overlay) {
            run.place_overlay(overlay);
            run.overlay_size = sizes.inspect(|sizes| sizes.watch(&measured_child(overlay)));
        }
        self.overlay = overlay;
        // The held item stays in its list now, and slides like the others.
        self.plan_transitions();
    }

    /// Writes where the overlay and every list item are drawn now.
    pub fn draw(&mut self) {
        if let (Some(run), Some(overlay)) = (&self.run, &self.overlay) {
            dom::set_style(overlay, "transform", Some(&transform_text(run.modified)));
        }
        let layouts: HashMap<usize, Layout> = self
            .lists
            .iter()
            .filter_map(|(number, list)| Some((*number, self.layout_of(list)?)))
            .collect();
        let texts: Vec<Option<String>> = self
            .items
            .iter()
            .filter_map(|(id, item)| {
                let layout = layouts.get(&item.list?);
                Some(layout.and_then(|layout| self.transform_now(layout, id, item)))
            })
            .collect();
        let items = self.items.iter_mut().map(|(_, item)| item);
        let in_lists = items.filter(|item| item.list.is_some());
        for (item, text) in in_lists.zip(texts) {
            item.write_transform(text);
        }
    }

    /// `None` for a list the held item does not move in.
    fn layout_of(&self, list: &List) -> Option<Layout> {
        let run = self.run.as_ref()?;
        let (active, over) = (list.position(&run.id)?, list.position(run.over.as_ref()?)?);
        let rects: Vec<Option<Rect>> = list
            .items
            .iter()
            .map(|item| run.measured.get(item).map(|measured| measured.rect))
            .collect();
        Some(Layout {
            direction: list.direction,
            places: list.items.iter().cloned().zip(0..).collect(),
            active,
            over,
            rects,
        })
    }

    fn transform_now(&self, layout: &Layout, id: &DragId, item: &Item) -> Option<String> {
        let run = self.run.as_ref()?;
        if *id == run.id && self.overlay.is_none() {
            // Without an overlay the item itself moves, stretched to the one it is over.
            layout.rects.get(layout.over).copied().flatten()?;
            let by = run.applied;
            if item.move_style == MoveStyle::Exact {
                return Some(MoveStyle::Exact.text(by));
            }
            let (scale_x, scale_y) = run.source.scale();
            return Some(scaled_transform_text(by, scale_x, scale_y));
        }
        let by = displacement(
            layout.direction,
            &layout.rects,
            Some(run.source.now()),
            layout.active,
            layout.over,
            *layout.places.get(id)?,
        );
        by.map(|by| item.move_style.text(by))
    }

    /// While something is held, every list item slides to a new place, but not the held one itself.
    ///
    /// An item that moves gets its transition with its transform. The others get theirs a few in each
    /// frame, from [`Self::write_some_transitions`].
    fn plan_transitions(&mut self) {
        let Some(run) = &self.run else {
            return;
        };
        for (id, item) in self.items.iter_mut() {
            let follows_pointer = *id == run.id && !run.keyboard && self.overlay.is_none();
            item.slides = item.list.is_some() && !follows_pointer;
        }
    }

    /// True while there are more.
    pub fn write_some_transitions(&mut self) -> bool {
        let mut due = self
            .items
            .iter_mut()
            .map(|(_, item)| item)
            .filter(|item| item.slides != item.slides_written);
        due.by_ref()
            .take(TRANSITIONS_A_FRAME)
            .for_each(Item::write_transition);
        due.next().is_some()
    }

    /// Scrolls the list whose edge the pointer is at, outermost first.
    ///
    /// The original decides again only when the pointer or the lists are other ones, and then its clock
    /// starts anew. So a scroll alone changes nothing here.
    pub fn scroll_at_edge(&mut self, settings: AutoScroll, other_scrollers: bool) {
        let Some(run) = self.run.as_mut() else {
            return;
        };
        let pointer = run.start + run.translate;
        let asked = Some((pointer, run.intent));
        if !other_scrollers && run.edge_asked == asked {
            return;
        }
        run.edge_asked = asked;
        run.edge = None;
        if !settings.enabled || run.keyboard {
            return;
        }
        let wanted = run.scrollers.iter().rev().find_map(|element| {
            let by = edge_scroll(pointer, &dom::scroller(element), settings, run.intent);
            // An edge of no width gives a speed that is no number. The browser takes that for none.
            (by.x.abs() > 0.0 || by.y.abs() > 0.0).then(|| (element.clone(), by))
        });
        run.edge =
            wanted.and_then(|(scroller, by)| Every::new(5, move || dom::scroll_by(&scroller, by)));
    }

    /// An arrow key. True when the item moved, and false when a list scrolls under it instead.
    pub fn step(&mut self, arrow: Arrow) -> bool {
        let Some(run) = self.run.as_mut() else {
            return false;
        };
        let dragged = run.dragged.moved(run.modified);
        let here = Point::new(dragged.left, dragged.top);
        let place_of = |id: &str| {
            let list = self.items.get(id)?.list?;
            let index = self.lists.get(&list)?.position(id)?;
            Some(ListPlace { list, index })
        };
        let scrolls_apart = |id: &str| {
            let node = self.items.get(id).and_then(|item| item.node.as_ref());
            let theirs = node.map(dom::scrollers_of).unwrap_or_default();
            theirs
                .iter()
                .enumerate()
                .any(|(index, scroller)| run.scrollers.get(index) != Some(scroller))
        };
        let wanted = step_to(
            arrow,
            &KeyboardInput {
                active: &run.id,
                over: run.over.as_ref(),
                dragged,
                targets: &run.targets(),
                place_of: &place_of,
                scrolls_apart: &scrolls_apart,
            },
        );
        let scrollers: Vec<Scroller> = run.scrollers.iter().map(dom::scroller).collect();
        let reference = *run.keyboard_reference.get_or_insert(here);
        let Some(wanted) = wanted else {
            return false;
        };
        match follow_with_scroll(arrow, here, wanted, &scrollers) {
            KeyStep::ScrollTo { scroller, offset } => {
                if let Some(element) = run.scrollers.get(scroller) {
                    dom::glide_to(element, offset);
                }
                false
            }
            KeyStep::Move { scroll, correction } => {
                if let Some((element, by)) =
                    scroll.and_then(|(index, by)| Some((run.scrollers.get(index)?, by)))
                {
                    dom::glide_to(element, dom::scroll_offset(element) + by);
                }
                run.translate = wanted - reference + correction;
                true
            }
        }
    }

    /// Notes what has the keyboard in the held item, before the page moves its element.
    pub fn note_focus(&mut self) {
        let focus = self.focus_in_held();
        if let Some(run) = self.run.as_mut() {
            run.held_focus = focus.or(run.held_focus.take());
        }
    }

    pub fn take_focus(&mut self) -> Option<HtmlElement> {
        self.run.as_mut()?.held_focus.take()
    }

    fn focus_in_held(&self) -> Option<HtmlElement> {
        let item = self.items.get(&self.run.as_ref()?.id)?;
        dom::focus_in(item.node.as_ref()?)
    }

    /// A list got other items while something is held. They slide from where they were.
    pub fn list_changed(&mut self, list: usize, before: &[DragId]) {
        let Some(run) = self.run.as_ref() else {
            return;
        };
        let rects: HashMap<DragId, Rect> = before
            .iter()
            .filter_map(|id| Some((id.clone(), run.rect_of(id)?)))
            .collect();
        let places = self.sliding_to(list, before);
        self.measure();
        self.slide_from(list, &places, &rects);
        self.plan_transitions();
        self.draw();
    }

    /// The place each item of a list is sliding to.
    fn sliding_to(&self, list: usize, items: &[DragId]) -> HashMap<DragId, usize> {
        let held = self.run.as_ref().filter(|_| self.lists.contains_key(&list));
        let place =
            |id: Option<&DragId>| id.and_then(|id| items.iter().position(|item| item == id));
        let (active, over) = (
            place(held.map(|run| &run.id)),
            place(held.and_then(|run| run.over.as_ref())),
        );
        let sorted = match (active, over) {
            (Some(active), Some(over)) => super::sorting::array_move(items, active, over),
            _ => items.to_vec(),
        };
        sorted
            .into_iter()
            .enumerate()
            .map(|(index, id)| (id, index))
            .collect()
    }

    /// Items that are not where they were sliding to start at their old place and slide from it.
    fn slide_from(
        &mut self,
        list: usize,
        places: &HashMap<DragId, usize>,
        rects: &HashMap<DragId, Rect>,
    ) {
        let Some(items) = self.lists.get(&list).map(|list| list.items.clone()) else {
            return;
        };
        // All are read before one is written, so the browser lays the page out once.
        let moves = items.iter().enumerate().filter_map(|(index, id)| {
            let elsewhere = places.get(id).is_some_and(|place| *place != index);
            let before = rects.get(id).filter(|_| elsewhere)?;
            let item = self.items.get(id)?;
            let node = item.node.clone()?;
            let now = dom::resting_rect(&node, &self.faults);
            let by = Point::new(before.left - now.left, before.top - now.top);
            (by != Point::default()).then(|| (id, node, item.move_style.text(by)))
        });
        let moves: Vec<(&DragId, Element, String)> = moves.collect();
        let mut last = None;
        for (id, node, text) in moves {
            self.put_to(id, Some(text), false);
            last = Some(node);
        }
        if let Some(node) = last {
            dom::apply_styles(&node);
        }
    }

    /// Lets go. The lists are put right by [`Engine::settle`], once the screen has drawn the result.
    pub fn finish(&mut self) -> Option<Run> {
        let ids: Vec<usize> = self.lists.keys().copied().collect();
        let lists = ids
            .into_iter()
            .filter_map(|list| {
                let items = self.lists.get(&list)?.items.clone();
                let places = self.sliding_to(list, &items);
                Some((list, (items, places)))
            })
            .collect();
        let held_focus = self.focus_in_held();
        let run = self.run.take()?;
        self.ended = Some(Ended {
            id: run.id.clone(),
            serial: run.serial,
            focused: run.focused.clone(),
            held_focus,
            rects: run
                .measured
                .keys()
                .filter_map(|id| Some((id.clone(), run.rect_of(id)?)))
                .collect(),
            lists,
            transforms: Vec::new(),
        });
        Some(run)
    }

    /// Draws every item where its list has it, without a slide, and keeps where each one was for [`Engine::settle`].
    ///
    /// After a drop the transforms go before the screen moves the elements, as in React. A browser scrolls a list by what it
    /// has in view when an element with the keyboard moves in it, and with the transforms still there it would not. They go
    /// after the screen heard of the drop: when it reads the page then, the browser sees the items at rest, and none slides back.
    pub fn take_transforms(&mut self) {
        let written = |(id, item): (&DragId, &Item)| Some((id.clone(), item.written.clone()?));
        let transforms: Vec<(DragId, String)> = self.items.iter().filter_map(written).collect();
        for (id, _) in &transforms {
            self.put_to(id, None, false);
        }
        if let Some(ended) = self.ended.as_mut() {
            ended.transforms = transforms;
        }
    }

    fn put_to(&mut self, id: &DragId, text: Option<String>, slides: bool) {
        if let Some(item) = self.items.get_mut(id) {
            item.slides = slides;
            item.write_transform(text);
        }
    }

    /// After a drop. An item that is where it was sliding to stays put. One that is not slides back.
    pub fn settle(&mut self) -> Option<Ended> {
        let ended = self.ended.take()?;
        let mut sliding: HashSet<DragId> = HashSet::new();
        let mut has_changed = false;
        for (list, (items, places)) in &ended.lists {
            let Some(now) = self.lists.get(list).map(|list| list.items.clone()) else {
                continue;
            };
            if now != *items {
                has_changed = true;
                self.slide_from(*list, places, &ended.rects);
            }
            let moves = |(index, id): (usize, &DragId)| {
                let elsewhere = places.get(id).is_some_and(|place| *place != index);
                elsewhere.then(|| id.clone())
            };
            sliding.extend(now.iter().enumerate().filter_map(moves));
        }
        self.put_back(&ended.transforms, &sliding, has_changed);
        let in_lists = |(id, item): (&DragId, &Item)| item.list.is_some().then(|| id.clone());
        let ids: Vec<DragId> = self.items.iter().filter_map(in_lists).collect();
        for id in ids {
            let slides = sliding.contains(&id);
            self.put_to(&id, None, slides);
        }
        Some(ended)
    }

    /// An item that has to slide after all starts where it was at the drop.
    fn put_back(
        &mut self,
        transforms: &[(DragId, String)],
        sliding: &HashSet<DragId>,
        has_changed: bool,
    ) {
        let mut last = None;
        for (id, text) in transforms.iter().filter(|(id, _)| sliding.contains(id)) {
            let item = self.items.get(id).filter(|item| item.written.is_none());
            let Some(item) = item else {
                continue;
            };
            last.clone_from(&item.node);
            // With the lists as they were, the browser has not looked at the styles since, and no slide is cut short.
            self.put_to(id, Some(text.clone()), !has_changed);
        }
        if let Some(node) = last.filter(|_| has_changed) {
            dom::apply_styles(&node);
        }
    }

    /// Once the slides of [`Engine::settle`] are over.
    pub fn end_slides(&mut self) {
        if self.run.is_none() {
            self.items
                .iter_mut()
                .for_each(|(_, item)| item.slides = false);
        }
    }

    /// The overlay's and the item's transforms for the slide home: from, to. `None` when there is none.
    pub fn slide_home(&mut self, id: &DragId) -> Option<(Element, Element, String, String)> {
        let overlay = self.overlay.take()?;
        let node = self.items.get(id)?.node.clone()?;
        dom::show_if_outside(&node, dom::resting_rect(&node, &self.faults));
        let from = dom::drawn_offset(&overlay, &self.faults);
        let (drawn, home) = (
            dom::drawn_rect(&measured_child(&overlay)),
            dom::resting_rect(&node, &self.faults),
        );
        let to = from - Point::new(drawn.left - home.left, drawn.top - home.top);
        let (from, to) = (transform_text(from), transform_text(to));
        (from != to).then_some((overlay, node, from, to))
    }
}

/// The original measures the overlay's only child, when it has one.
fn measured_child(overlay: &Element) -> Element {
    let children = overlay.children();
    match children.item(0) {
        Some(child)
            if children.length() == 1 && child.dyn_ref::<web_sys::HtmlElement>().is_some() =>
        {
            child
        }
        _ => overlay.clone(),
    }
}

/// Reads where one target is. `since` is the first group its place in the lists may belong to.
fn read_place(
    scrolled: &mut Vec<ScrollGroup>,
    since: usize,
    node: &Element,
    faults: &Faults,
) -> Measured {
    let parent = node.parent_node();
    let mut groups = scrolled.iter().enumerate().skip(since);
    let known = groups.find(|(_, group)| group.parent == parent);
    let group = known.map(|(place, _)| place).unwrap_or_else(|| {
        scrolled.push(ScrollGroup::around(node, parent));
        scrolled.len() - 1
    });
    Measured {
        rect: dom::resting_rect(node, faults),
        group,
    }
}

fn total_offset(scrollers: &[Element]) -> Point {
    scrollers.iter().fold(Point::default(), |sum, scroller| {
        sum + dom::scroll_offset(scroller)
    })
}

impl Run {
    /// An item that was just picked up at `dragged`. Nothing else is read yet.
    fn new(id: DragId, keyboard: bool, start: Point, dragged: Rect) -> Self {
        Self {
            id,
            serial: 0,
            keyboard,
            start,
            translate: Point::default(),
            modified: Point::default(),
            adjusted: Point::default(),
            applied: Point::default(),
            dragged,
            is_drawn: false,
            source: Source::new(dragged),
            source_watch: None,
            around: None,
            measured: IndexMap::new(),
            scrolled: Vec::new(),
            scrollers: Vec::new(),
            scrollers_of: None,
            scroll_at_start: None,
            over: None,
            over_seen: None,
            collisions: Vec::new(),
            intent: Intent::default(),
            keyboard_reference: None,
            listeners: Vec::new(),
            late_listeners: Vec::new(),
            scroll_listeners: Vec::new(),
            sizes: None,
            overlay_size: None,
            overlay_place: dragged,
            focused: None,
            held_focus: None,
            edge: None,
            edge_asked: None,
        }
    }

    /// The next question of a modifier reads the element around the item again.
    fn read_around_again(&self) {
        if let Some(around) = &self.around {
            around.is_old.set(true);
        }
    }

    /// What is dragged has another size now, at the same place. True when that is news.
    fn resize(&mut self, Rect { width, height, .. }: Rect) -> bool {
        let before = self.dragged;
        self.dragged = Rect {
            width,
            height,
            ..before
        };
        before != self.dragged
    }

    /// Draws the overlay where the held item is, when the page moved that since, and reads where its content is.
    fn place_overlay(&mut self, overlay: &Element) {
        let place = self.source.first();
        if self.overlay_place != place {
            let sides = [
                ("left", place.left),
                ("top", place.top),
                ("width", place.width),
                ("height", place.height),
            ];
            for (name, pixels) in sides {
                dom::set_style(overlay, name, Some(&format!("{pixels}px")));
            }
            self.overlay_place = place;
        }
        self.dragged = dom::drawn_rect(&measured_child(overlay));
    }

    fn group_moves(&self) -> Vec<Point> {
        self.scrolled.iter().map(ScrollGroup::moved).collect()
    }

    fn targets(&self) -> Vec<Target> {
        let moves = self.group_moves();
        self.measured
            .iter()
            .map(|(id, measured)| Target {
                id: id.clone(),
                rect: measured
                    .rect
                    .moved(moves.get(measured.group).copied().unwrap_or_default()),
            })
            .collect()
    }

    fn rect_of(&self, id: &DragId) -> Option<Rect> {
        let measured = self.measured.get(id)?;
        let group = self.scrolled.get(measured.group)?;
        Some(measured.rect.moved(group.moved()))
    }
}

#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;
