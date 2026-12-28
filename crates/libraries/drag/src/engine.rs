//! The drag in progress: what is held, where every target is, and what the lists look like meanwhile.
//!
//! While an item is held, the engine writes the transforms of the list items and of the overlay straight
//! to their elements. No screen is drawn again for a pointer move.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use indexmap::IndexMap;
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
    /// The same component, drawn again.
    fn update(&mut self, now: Item) {
        self.kind = now.kind;
        self.can_drag = now.can_drag;
        self.can_drop = now.can_drop;
        self.list = now.list;
        self.move_style = now.move_style;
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
struct ScrollGroup {
    parent: Option<Node>,
    scrollers: Vec<Element>,
    at_measure: Point,
}

pub(crate) struct Run {
    pub id: DragId,
    pub keyboard: bool,
    kind: Option<&'static str>,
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
    source: Source,
    source_watch: Option<PlaceWatch>,
    container: Option<Rect>,
    measured: IndexMap<DragId, Measured>,
    scrolled: Vec<ScrollGroup>,
    scrollers: Vec<Element>,
    scrollers_of: Option<Node>,
    scroll_at_start: Option<Point>,
    over: Option<DragId>,
    collisions: Vec<Collision>,
    intent: Intent,
    keyboard_reference: Option<Point>,
    pub listeners: Vec<Listener>,
    /// The ones that stay for a moment after the drop.
    pub late_listeners: Vec<Listener>,
    pub scroll_listeners: Vec<Listener>,
    pub sizes: Option<SizeWatch>,
    pub overlay_size: Option<Resizes>,
    /// The element that takes the keyboard back after a keyboard drag.
    pub focused: Option<Element>,
    /// Scrolls the list whose edge the pointer is at, and what that was decided on.
    edge: Option<Every>,
    edge_asked: Option<(Point, Intent)>,
}

/// A list's items, and the place each one was sliding to.
type SlidingList = (Rc<Vec<DragId>>, HashMap<DragId, usize>);

/// What the lists looked like when a drag ended.
pub(crate) struct Ended {
    pub id: DragId,
    pub focused: Option<Element>,
    /// What had the keyboard in the item when a mouse let go of it.
    pub held_focus: Option<HtmlElement>,
    lists: HashMap<usize, SlidingList>,
    rects: HashMap<DragId, Rect>,
}

pub(crate) struct Pressed {
    pub id: DragId,
    pub start: Point,
    pub listeners: Vec<Listener>,
    pub late_listeners: Vec<Listener>,
}

#[derive(Default)]
pub(crate) struct Engine {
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

    pub fn is_measured(&self) -> bool {
        self.run
            .as_ref()
            .is_some_and(|run| !run.measured.is_empty())
    }

    /// Picks `id` up. The targets are measured once the screen is drawn for the drag. `None` when its element is gone.
    pub fn begin(&mut self, id: &DragId, start: Point, keyboard: bool) -> Option<()> {
        let item = self.items.get(id)?;
        let node = item.node.clone()?;
        let rect = dom::resting_rect(&node);
        self.run = Some(Run {
            id: id.clone(),
            keyboard,
            kind: item.kind,
            start,
            translate: Point::default(),
            modified: Point::default(),
            adjusted: Point::default(),
            applied: Point::default(),
            dragged: rect,
            source: Source::new(rect),
            source_watch: None,
            container: node.parent_element().map(|parent| dom::drawn_rect(&parent)),
            measured: IndexMap::new(),
            scrolled: Vec::new(),
            scrollers: Vec::new(),
            scrollers_of: None,
            scroll_at_start: None,
            over: None,
            collisions: Vec::new(),
            intent: Intent::default(),
            keyboard_reference: None,
            listeners: Vec::new(),
            late_listeners: Vec::new(),
            scroll_listeners: Vec::new(),
            sizes: None,
            overlay_size: None,
            focused: None,
            edge: None,
            edge_asked: None,
        });
        self.ended = None;
        self.overlay = None;
        self.plan_transitions();
        self.redraw([Some(id), None]);
        Some(())
    }

    fn source_node(&self) -> Option<Element> {
        let node = self.items.get(&self.run.as_ref()?.id)?.node.clone()?;
        // One that left the page keeps its last reading.
        node.is_connected().then_some(node)
    }

    /// Reads where the held item itself is, once the screen is drawn for the drag.
    pub fn source_drawn(&mut self) {
        let rect = self.source_node().map(|node| dom::resting_rect(&node));
        if let (Some(rect), Some(run)) = (rect, self.run.as_mut()) {
            run.source.drawn(rect);
            if self.overlay.is_none() {
                run.dragged = rect;
            }
        }
    }

    /// Reads it again. True when that is news.
    pub fn read_source(&mut self) -> bool {
        let rect = self.source_node().map(|node| dom::resting_rect(&node));
        let (Some(rect), Some(run)) = (rect, self.run.as_mut()) else {
            return false;
        };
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
        run.measured.clear();
        run.scrolled.clear();
        for (id, item) in order.iter().filter_map(|place| self.items.at(*place)) {
            let (true, Some(node)) = (item.can_drop, &item.node) else {
                continue;
            };
            let parent = node.parent_node();
            let known = run.scrolled.iter().position(|group| group.parent == parent);
            let group = known.unwrap_or_else(|| {
                let scrollers = dom::scrollers_of(node);
                run.scrolled.push(ScrollGroup {
                    parent,
                    at_measure: total_offset(&scrollers),
                    scrollers,
                });
                run.scrolled.len() - 1
            });
            run.measured.insert(
                id.clone(),
                Measured {
                    rect: dom::resting_rect(node),
                    group,
                },
            );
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

    /// Reads where one target is, and leaves the others as they were read before.
    pub fn measure_one(&mut self, element: &Element) {
        let mut items = self.items.iter();
        let found = items.find(|(_, item)| item.node.as_ref() == Some(element));
        let (Some((id, _)), Some(run)) = (found, self.run.as_mut()) else {
            return;
        };
        let Some(measured) = run.measured.get_mut(id) else {
            return;
        };
        let scrollers = dom::scrollers_of(element);
        // A group of its own, because the lists may have scrolled since the others were read.
        *measured = Measured {
            rect: dom::resting_rect(element),
            group: run.scrolled.len(),
        };
        run.scrolled.push(ScrollGroup {
            parent: None,
            at_measure: total_offset(&scrollers),
            scrollers,
        });
    }

    /// The overlay's content has another size now. True when that is news.
    pub fn resize_dragged(&mut self, content: &Element) -> bool {
        let Some(run) = self.run.as_mut() else {
            return false;
        };
        let Rect { width, height, .. } = dom::drawn_rect(content);
        let changed = (run.dragged.width, run.dragged.height) != (width, height);
        run.dragged = Rect {
            width,
            height,
            ..run.dragged
        };
        changed
    }

    /// A pointer move, or a step of the keys.
    pub fn move_to(&mut self, point: Point) {
        if let Some(run) = self.run.as_mut() {
            let translate = point - run.start;
            run.intent.note(run.translate, translate);
            run.translate = translate;
        }
    }

    pub fn ask_modifier(&self) -> Option<ModifierInput> {
        let run = self.run.as_ref()?;
        Some(ModifierInput {
            by: run.translate - self.shift(run),
            active: run.id.clone(),
            dragged: run.dragged,
            container: run.container,
            scrollers: run.scrollers.iter().map(dom::drawn_rect).collect(),
            window: dom::window_rect(),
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
            Some(Over {
                id: id.clone(),
                kind: self.items.get(id)?.kind,
                rect: run.rect_of(id)?,
                place: self.place(id),
            })
        });
        Some(DragEvent {
            active: Held {
                id: run.id.clone(),
                kind: run.kind,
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
    pub fn show_overlay(&mut self, overlay: Element, sizes: Option<Resizes>) {
        if let Some(run) = self.run.as_mut() {
            let content = measured_child(&overlay);
            run.dragged = dom::drawn_rect(&content);
            if let Some(sizes) = &sizes {
                sizes.watch(&content);
            }
            run.overlay_size = sizes;
        }
        self.overlay = Some(overlay);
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
        let texts: Vec<(DragId, Option<String>)> = self
            .items
            .iter()
            .filter_map(|(id, item)| {
                let layout = layouts.get(&item.list?);
                let text = layout.and_then(|layout| self.transform_now(layout, id, item));
                Some((id.clone(), text))
            })
            .collect();
        for (id, text) in texts {
            self.write_transform(&id, text);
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
        )?;
        Some(item.move_style.text(by))
    }

    /// `None` puts the item back as its screen draws it.
    fn write_transform(&mut self, id: &DragId, text: Option<String>) {
        let Some(item) = self.items.get_mut(id) else {
            return;
        };
        if item.written == text {
            return;
        }
        item.write_transition();
        if let Some(node) = &item.node {
            let resting = item.move_style.at_rest();
            dom::set_style(node, "transform", text.as_deref().or(resting.as_deref()));
        }
        item.written = text;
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
        let Some(run) = self.run.as_ref() else {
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
        let elements = run.scrollers.clone();
        let Some(run) = self.run.as_mut() else {
            return false;
        };
        let reference = *run.keyboard_reference.get_or_insert(here);
        let Some(wanted) = wanted else {
            return false;
        };
        match follow_with_scroll(arrow, here, wanted, &scrollers) {
            KeyStep::ScrollTo { scroller, offset } => {
                if let Some(element) = elements.get(scroller) {
                    dom::glide_to(element, offset);
                }
                false
            }
            KeyStep::Move { scroll, correction } => {
                if let Some((element, by)) =
                    scroll.and_then(|(index, by)| Some((elements.get(index)?, by)))
                {
                    dom::glide_to(element, dom::scroll_offset(element) + by);
                }
                run.translate = wanted - reference + correction;
                true
            }
        }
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
            let node = self.items.get(id)?.node.clone()?;
            let now = dom::resting_rect(&node);
            let by = Point::new(before.left - now.left, before.top - now.top);
            (by != Point::default()).then_some((id, node, by))
        });
        let moves: Vec<(&DragId, Element, Point)> = moves.collect();
        for (id, _, by) in &moves {
            let text = self.items.get_mut(id).map(|item| {
                item.slides = false;
                item.move_style.text(*by)
            });
            self.write_transform(id, text);
        }
        if let Some((_, node, _)) = moves.last() {
            dom::apply_styles(node);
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
        let run = self.run.take()?;
        let node = self.items.get(&run.id).and_then(|item| item.node.as_ref());
        self.ended = Some(Ended {
            id: run.id.clone(),
            focused: run.focused.clone(),
            held_focus: node
                .filter(|_| run.focused.is_none())
                .and_then(dom::focus_in),
            rects: run
                .measured
                .keys()
                .filter_map(|id| Some((id.clone(), run.rect_of(id)?)))
                .collect(),
            lists,
        });
        Some(run)
    }

    /// After a drop. An item that is where it was sliding to stays put. One that is not slides back.
    pub fn settle(&mut self) -> Option<Ended> {
        let ended = self.ended.take()?;
        let mut sliding: HashSet<DragId> = HashSet::new();
        for (list, (items, places)) in &ended.lists {
            let Some(now) = self.lists.get(list).map(|list| list.items.clone()) else {
                continue;
            };
            if now != *items {
                self.slide_from(*list, places, &ended.rects);
            }
            let moves = |(index, id): (usize, &DragId)| {
                let elsewhere = places.get(id).is_some_and(|place| *place != index);
                elsewhere.then(|| id.clone())
            };
            sliding.extend(now.iter().enumerate().filter_map(moves));
        }
        let ids: Vec<DragId> = self.items.iter().map(|(id, _)| id.clone()).collect();
        for id in ids {
            if let Some(item) = self.items.get_mut(&id).filter(|item| item.list.is_some()) {
                item.slides = sliding.contains(&id);
                self.write_transform(&id, None);
            }
        }
        Some(ended)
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
        dom::show_if_outside(&node, dom::resting_rect(&node));
        let from = dom::drawn_offset(&overlay);
        let (drawn, home) = (
            dom::drawn_rect(&measured_child(&overlay)),
            dom::resting_rect(&node),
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

fn total_offset(scrollers: &[Element]) -> Point {
    scrollers.iter().fold(Point::default(), |sum, scroller| {
        sum + dom::scroll_offset(scroller)
    })
}

impl Run {
    fn group_moves(&self) -> Vec<Point> {
        self.scrolled
            .iter()
            .map(|group| group.at_measure - total_offset(&group.scrollers))
            .collect()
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
        Some(
            measured
                .rect
                .moved(group.at_measure - total_offset(&group.scrollers)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(component: usize) -> Item {
        let options = DragItemOptions::sortable("unused");
        Item::new(component, &options, None, Arc::new(|| {}))
    }

    fn order(engine: &Engine) -> Vec<(&str, usize)> {
        engine
            .items
            .iter()
            .map(|(id, item)| (&**id, item.key))
            .collect()
    }

    #[test]
    fn a_component_with_another_id_comes_last_and_keeps_its_element() {
        let mut engine = Engine::default();
        engine.register(&"a".into(), item(1));
        engine.register(&"b".into(), item(2));
        engine.item_of(1).unwrap().written = Some("moved".to_owned());
        engine.register(&"c".into(), item(1));
        assert_eq!(order(&engine), [("b", 2), ("c", 1)]);
        assert_eq!(engine.item_of(1).unwrap().written.as_deref(), Some("moved"));
    }

    /// The list of a column stands among the sorted columns, and fades its color under a held card by itself.
    #[test]
    fn a_place_to_drop_on_is_in_no_list() {
        let in_list = |options| Item::new(1, &options, Some(7), Arc::new(|| {})).list;
        assert_eq!(in_list(DragItemOptions::sortable("a")), Some(7));
        assert_eq!(in_list(DragItemOptions::target("a")), None);
    }

    #[test]
    fn an_id_belongs_to_the_component_that_came_anew_with_it() {
        let mut engine = Engine::default();
        engine.register(&"a".into(), item(1));
        engine.register(&"b".into(), item(2));
        engine.register(&"a".into(), item(3));
        assert_eq!(order(&engine), [("b", 2), ("a", 3)]);
        // The first one is still there, and does not take the id back when it is drawn again.
        engine.register(&"a".into(), item(1));
        assert_eq!(order(&engine), [("b", 2), ("a", 3)]);
        assert!(engine.item_of(1).is_some());
        engine.unregister(1);
        assert!(engine.item_of(1).is_none());
        assert_eq!(order(&engine), [("b", 2), ("a", 3)]);
        engine.unregister(3);
        assert_eq!(order(&engine), [("b", 2)]);
    }
}
