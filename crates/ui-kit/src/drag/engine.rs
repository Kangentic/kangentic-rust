//! The drag in progress: what is held, where every target is, and what the lists look like meanwhile.
//!
//! While an item is held, the engine writes the transforms of the list items and of the overlay straight
//! to their elements. No screen is drawn again for a pointer move.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use indexmap::IndexMap;
use wasm_bindgen::JsCast;
use web_sys::{Element, Node};

use super::collision::{Collision, CollisionInput, DragId, Target};
use super::dom::{self, Every, Listener, SizeWatch};
use super::geometry::{MoveStyle, Point, Rect, transform_text};
use super::keyboard::{Arrow, KeyboardInput, ListPlace, step_to};
use super::scrolling::{AutoScroll, Intent, KeyStep, Scroller, edge_scroll, follow_with_scroll};
use super::sorting::{Direction, displacement};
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
            list,
            move_style: options.move_style,
            written: None,
            slides: false,
            slides_written: false,
            redraw,
        }
    }
}

impl Item {
    fn write_transition(&mut self) {
        if let (true, Some(node)) = (self.slides != self.slides_written, &self.node) {
            dom::set_style(node, "transition", self.slides.then_some(SLIDE));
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
    /// The dragged item, or its overlay, where it was picked up.
    pub dragged: Rect,
    source_rect: Rect,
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
    pub scroll_listeners: Vec<Listener>,
    pub sizes: Option<SizeWatch>,
    /// The element that takes the keyboard back after a keyboard drag.
    pub focused: Option<Element>,
    edge: Option<(EdgeScroll, Every)>,
}

/// The list that scrolls because the pointer is at its edge, and by how much each time.
type EdgeScroll = Rc<std::cell::RefCell<(Element, Point)>>;

/// A list's items, and the place each one was sliding to.
type SlidingList = (Rc<Vec<DragId>>, HashMap<DragId, usize>);

/// What the lists looked like when a drag ended.
pub(crate) struct Ended {
    pub id: DragId,
    pub focused: Option<Element>,
    lists: HashMap<usize, SlidingList>,
    rects: HashMap<DragId, Rect>,
}

pub(crate) struct Pressed {
    pub id: DragId,
    pub start: Point,
    pub listeners: Vec<Listener>,
}

#[derive(Default)]
pub(crate) struct Engine {
    pub items: IndexMap<DragId, Item>,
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

    pub fn register(&mut self, id: &DragId, item: Item) {
        let key = item.key;
        // The same component under another id: its element stays.
        let before = self
            .items
            .iter()
            .find(|(known, known_item)| known_item.key == key && *known != id)
            .map(|(known, _)| known.clone())
            .and_then(|known| self.items.shift_remove(&known));
        match self.items.get_mut(id) {
            Some(known) if known.key == key => {
                known.kind = item.kind;
                known.can_drag = item.can_drag;
                known.can_drop = item.can_drop;
                known.list = item.list;
                known.move_style = item.move_style;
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
                self.items.insert(id.clone(), item);
            }
        }
    }

    pub fn unregister(&mut self, key: usize) {
        self.items.retain(|_, item| item.key != key);
    }

    pub fn item_of(&mut self, key: usize) -> Option<&mut Item> {
        self.items.values_mut().find(|item| item.key == key)
    }

    pub fn holds(&self, id: &DragId) -> bool {
        self.run.as_ref().is_some_and(|run| run.id == *id)
    }

    pub fn is_over(&self, id: &DragId) -> bool {
        self.run.as_ref().is_some_and(|run| run.over.as_ref() == Some(id))
    }

    /// Draws the items again whose own answer to [`Self::holds`] or [`Self::is_over`] changed.
    pub fn redraw(&self, ids: [Option<&DragId>; 2]) {
        for item in ids.into_iter().flatten().filter_map(|id| self.items.get(id)) {
            (item.redraw)();
        }
    }

    pub fn is_measured(&self) -> bool {
        self.run.as_ref().is_some_and(|run| !run.measured.is_empty())
    }

    /// Picks `id` up. The targets are measured once the screen is drawn for the drag. `None` when its element is gone.
    pub fn begin(&mut self, id: &DragId, start: Point, keyboard: bool) -> Option<()> {
        let item = self.items.get(id)?;
        let node = item.node.clone()?;
        let source_rect = dom::resting_rect(&node);
        self.run = Some(Run {
            id: id.clone(),
            keyboard,
            kind: item.kind,
            start,
            translate: Point::default(),
            modified: Point::default(),
            adjusted: Point::default(),
            dragged: source_rect,
            source_rect,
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
            scroll_listeners: Vec::new(),
            sizes: None,
            focused: None,
            edge: None,
        });
        self.ended = None;
        self.plan_transitions();
        self.redraw([Some(id), None]);
        Some(())
    }

    /// Reads where every target is.
    pub fn measure(&mut self) {
        let Some(run) = self.run.as_mut() else {
            return;
        };
        run.measured.clear();
        run.scrolled.clear();
        for (id, item) in &self.items {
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
            by: run.translate,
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
        let over_now = collisions.first().map(|collision| collision.id.clone());
        run.collisions = collisions;
        let moved = if has_moved { self.event() } else { None };
        let over = if over_now == over_before {
            None
        } else {
            self.run.as_mut()?.over.clone_from(&over_now);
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
    pub fn show_overlay(&mut self, overlay: Element) {
        if let Some(run) = self.run.as_mut() {
            let content = measured_child(&overlay);
            run.dragged = dom::drawn_rect(&content);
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
        let texts: Vec<(DragId, Option<String>)> = self
            .items
            .iter()
            .filter(|(_, item)| item.list.is_some())
            .map(|(id, item)| (id.clone(), self.transform_now(id, item)))
            .collect();
        for (id, text) in texts {
            self.write_transform(&id, text);
        }
    }

    fn transform_now(&self, id: &DragId, item: &Item) -> Option<String> {
        let run = self.run.as_ref()?;
        let list = self.lists.get(&item.list?)?;
        let (active, over) = (list.position(&run.id)?, list.position(run.over.as_ref()?)?);
        if *id == run.id && self.overlay.is_none() {
            // Without an overlay the item itself moves, stretched to the one it is over.
            let over_rect = run.measured.get(run.over.as_ref()?)?.rect;
            let by = run.adjusted;
            if item.move_style == MoveStyle::Exact {
                return Some(MoveStyle::Exact.text(by));
            }
            return Some(format!(
                "translate3d({}px, {}px, 0) scaleX({}) scaleY({})",
                by.x.round(),
                by.y.round(),
                over_rect.width / run.source_rect.width,
                over_rect.height / run.source_rect.height
            ));
        }
        let rects: Vec<Option<Rect>> = list
            .items
            .iter()
            .map(|item| run.measured.get(item).map(|measured| measured.rect))
            .collect();
        let by = displacement(
            list.direction,
            &rects,
            Some(run.source_rect),
            active,
            over,
            list.position(id)?,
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
        for (id, item) in &mut self.items {
            let follows_pointer = *id == run.id && !run.keyboard && self.overlay.is_none();
            item.slides = item.list.is_some() && !follows_pointer;
        }
    }

    /// True while there are more.
    pub fn write_some_transitions(&mut self) -> bool {
        let mut due = self
            .items
            .values_mut()
            .filter(|item| item.slides != item.slides_written);
        due.by_ref()
            .take(TRANSITIONS_A_FRAME)
            .for_each(Item::write_transition);
        due.next().is_some()
    }

    /// Scrolls the list whose edge the pointer is at, outermost first.
    pub fn scroll_at_edge(&mut self, settings: AutoScroll) {
        let Some(run) = self.run.as_mut() else {
            return;
        };
        let pointer = run.start + run.translate;
        let wanted = run.scrollers.iter().rev().find_map(|element| {
            let by = edge_scroll(pointer, &dom::scroller(element), settings, run.intent);
            let scrolls = by.x.is_finite() && by.y.is_finite() && by != Point::default();
            scrolls.then(|| (element.clone(), by))
        });
        match (wanted.filter(|_| settings.enabled && !run.keyboard), &run.edge) {
            (None, _) => run.edge = None,
            (Some(wanted), Some((current, _))) => *current.borrow_mut() = wanted,
            (Some(wanted), None) => {
                let current = Rc::new(std::cell::RefCell::new(wanted));
                let each = current.clone();
                let every = Every::new(5, move || {
                    let (scroller, by) = &*each.borrow();
                    dom::scroll_by(scroller, *by);
                });
                run.edge = every.map(|every| (current, every));
            }
        }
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
                if let Some((element, by)) = scroll.and_then(|(index, by)| Some((elements.get(index)?, by))) {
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
        let place = |id: Option<&DragId>| id.and_then(|id| items.iter().position(|item| item == id));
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
    fn slide_from(&mut self, list: usize, places: &HashMap<DragId, usize>, rects: &HashMap<DragId, Rect>) {
        let Some(items) = self.lists.get(&list).map(|list| list.items.clone()) else {
            return;
        };
        let mut last = None;
        for (index, id) in items.iter().enumerate() {
            let elsewhere = places.get(id).is_some_and(|place| *place != index);
            let (true, Some(before)) = (elsewhere, rects.get(id)) else {
                continue;
            };
            let Some(node) = self.items.get(id).and_then(|item| item.node.clone()) else {
                continue;
            };
            let now = dom::resting_rect(&node);
            let by = Point::new(before.left - now.left, before.top - now.top);
            if by != Point::default() {
                let text = self.items.get_mut(id).map(|item| {
                    item.slides = false;
                    item.move_style.text(by)
                });
                self.write_transform(id, text);
                last = Some(node);
            }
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
        let run = self.run.take()?;
        self.ended = Some(Ended {
            id: run.id.clone(),
            focused: run.focused.clone(),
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
        let mut sliding: Vec<DragId> = Vec::new();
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
        let ids: Vec<DragId> = self.items.keys().cloned().collect();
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
            self.items.values_mut().for_each(|item| item.slides = false);
        }
    }

    /// The overlay's and the item's transforms for the slide home: from, to. `None` when there is none.
    pub fn slide_home(&self, id: &DragId) -> Option<(Element, Element, String, String)> {
        let overlay = self.overlay.clone()?;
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
        Some(child) if children.length() == 1 && child.dyn_ref::<web_sys::HtmlElement>().is_some() => child,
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
