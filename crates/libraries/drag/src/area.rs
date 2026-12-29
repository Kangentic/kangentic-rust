//! The components around the items: the area a drag stays in, its lists, and the copy under the pointer.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use dioxus::core::{Runtime, ScopeId};
use dioxus::prelude::*;
use kangentic_page::faults::Faults;
use wasm_bindgen::JsCast;
use web_sys::{Element as WebElement, Event as WebEvent, KeyboardEvent, PointerEvent};

use super::collision::{Collision, CollisionInput, DragId};
use super::dom::{self, Listener, PlaceWatch, Resizes, SizeWatch};
use super::engine::{Engine, List, News, Pressed};
use super::geometry::{Point, Rect, transform_text};
use super::keyboard::DragKey;
use super::reading::goes_far;
use super::sorting::Direction;
use super::{AutoScroll, DragEvent, DragHelp, DragNews, ModifierInput};

/// How many areas there were. It outlives a patch, so no two areas give an element the same id.
static AREAS: GlobalSignal<Cell<usize>> = Signal::global(|| Cell::new(0));

/// How the copy under the pointer goes away after a drop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DropMotion {
    /// It slides to where the item is now.
    #[default]
    Slide,
    /// It is gone at once, and the item shows.
    Hide,
}

/// One drag area, as its items and its overlay see it.
#[derive(Clone)]
pub(crate) struct Drag {
    runtime: Rc<Runtime>,
    scope: ScopeId,
    /// False once the area is gone. A browser callback can come after it.
    alive: Rc<Cell<bool>>,
    pub number: usize,
    pub engine: Rc<RefCell<Engine>>,
    pub help: Option<Rc<dyn DragHelp>>,
    rules: Rc<RefCell<Rules>>,
    pub active: Signal<Option<DragId>>,
    /// What the overlay shows, the newest first. Each one outlives its drag by the drop motion.
    shown: Signal<Vec<Shown>>,
    dropped: Signal<Option<DragId>>,
    announcement: Signal<String>,
    /// By the serial of what is shown.
    motions: Rc<RefCell<HashMap<usize, Motion>>>,
    escape: Rc<RefCell<Option<Listener>>>,
    refresh_planned: Rc<Cell<bool>>,
    transitions_planned: Rc<Cell<bool>>,
}

#[derive(Debug, Clone, PartialEq)]
struct Shown {
    id: DragId,
    /// A new element for every drag, so no motion of the last one stays on it.
    serial: usize,
    place: Rect,
    keyboard: bool,
}

/// A drop motion under way: the item that is hidden meanwhile, and its own opacity.
struct Motion {
    node: WebElement,
    opacity: String,
}

#[derive(Clone)]
struct Rules {
    collision: Callback<CollisionInput, Vec<Collision>>,
    modifier: Option<Callback<ModifierInput, Point>>,
    auto_scroll: AutoScroll,
    press_distance: f64,
    by_keyboard: bool,
    drop_motion: Option<Callback<DragId, DropMotion>>,
    on_start: Option<EventHandler<DragEvent>>,
    on_move: Option<EventHandler<DragEvent>>,
    on_over: Option<EventHandler<DragEvent>>,
    on_end: Option<EventHandler<DragEvent>>,
    on_cancel: Option<EventHandler<DragEvent>>,
}

/// The drag area around a component. `None` in an overlay, whose copy of an item is not an item.
#[derive(Clone)]
pub(crate) struct AreaContext(pub Option<Drag>);

/// The list around a component.
#[derive(Clone, Copy)]
pub(crate) struct ListContext(pub Option<usize>);

impl Drag {
    fn new(rules: Rules) -> Self {
        let runtime = Runtime::current();
        let by_keyboard = rules.by_keyboard;
        let areas = AREAS.peek();
        let drag = Self {
            scope: runtime.current_scope_id(),
            runtime,
            alive: Rc::new(Cell::new(true)),
            number: areas.replace(areas.get() + 1),
            engine: Rc::new(RefCell::new(Engine::new(Faults::here()))),
            help: try_consume_context(),
            rules: Rc::new(RefCell::new(rules)),
            active: Signal::new(None),
            shown: Signal::new(Vec::new()),
            dropped: Signal::new(None),
            announcement: Signal::new(String::new()),
            motions: Rc::default(),
            escape: Rc::default(),
            refresh_planned: Rc::default(),
            transitions_planned: Rc::default(),
        };
        if by_keyboard {
            drag.listen_to_escape();
        }
        drag
    }

    /// The area is gone. Everything that waits for the browser holds the area, so it is let go here.
    fn close(&self) {
        self.alive.set(false);
        self.escape.borrow_mut().take();
        let (pressed, run) = {
            let mut engine = self.engine.borrow_mut();
            (engine.pressed.take(), engine.run.take())
        };
        drop((pressed, run));
    }

    pub fn instructions_id(&self) -> String {
        format!("DndDescribedBy-{}", self.number)
    }

    fn rules(&self) -> Rules {
        self.rules.borrow().clone()
    }

    /// Runs what the browser calls outside of Dioxus. After the area is gone it does nothing.
    fn enter(&self, call: impl FnOnce(&Drag)) {
        if self.alive.get() {
            self.runtime.in_scope(self.scope, || call(self));
        }
    }

    fn after(&self, milliseconds: i32, call: impl FnOnce(&Drag) + 'static) {
        let drag = self.clone();
        dom::after(milliseconds, move || drag.enter(call));
    }

    fn next_frame(&self, call: impl FnOnce(&Drag) + 'static) {
        let drag = self.clone();
        dom::next_frame(move || drag.enter(call));
    }

    /// `None` in a test that draws natively.
    fn on_document(
        &self,
        name: &'static str,
        capture: bool,
        call: impl Fn(&Drag, &WebEvent) + 'static,
    ) -> Option<Listener> {
        Some(self.listener(dom::document()?.as_ref(), name, capture, call))
    }

    fn on_window(
        &self,
        name: &'static str,
        call: impl Fn(&Drag, &WebEvent) + 'static,
    ) -> Option<Listener> {
        Some(self.listener(dom::window()?.as_ref(), name, false, call))
    }

    fn listener(
        &self,
        target: &web_sys::EventTarget,
        name: &'static str,
        capture: bool,
        call: impl Fn(&Drag, &WebEvent) + 'static,
    ) -> Listener {
        let drag = self.clone();
        Listener::new(target, name, capture, move |event| {
            drag.enter(|drag| call(drag, &event))
        })
    }

    /// The pointer went down on an item. It is not a drag until the pointer has moved.
    pub fn press(&self, id: &DragId, event: &PointerEvent) {
        if self.is_busy() {
            return;
        }
        let cancel = |drag: &Drag, _: &WebEvent| drag.finish(true);
        let prevent = |_: &Drag, event: &WebEvent| event.prevent_default();
        let listeners = [
            self.on_document("pointermove", false, |drag, event| {
                drag.pointer_moved(event.unchecked_ref());
            }),
            self.on_document("pointerup", false, |drag, _| drag.finish(false)),
            self.on_document("pointercancel", false, cancel),
            self.on_document("visibilitychange", false, cancel),
            self.on_window("resize", cancel),
            self.on_window("dragstart", prevent),
            self.on_window("contextmenu", prevent),
        ];
        let late_listeners = [self.on_document("keydown", false, |drag, event| {
            if is_escape(event) {
                drag.finish(true);
            }
        })];
        self.engine.borrow_mut().pressed = Some(Pressed {
            id: id.clone(),
            start: dom::point_of(event),
            listeners: listeners.into_iter().flatten().collect(),
            late_listeners: late_listeners.into_iter().flatten().collect(),
        });
    }

    /// Whether something is pressed or held. The original takes no second one.
    fn is_busy(&self) -> bool {
        let engine = self.engine.borrow();
        engine.pressed.is_some() || engine.run.is_some()
    }

    fn pointer_moved(&self, event: &PointerEvent) {
        let point = dom::point_of(event);
        let distance = self.rules.borrow().press_distance;
        let pressed = {
            let mut engine = self.engine.borrow_mut();
            match &engine.pressed {
                Some(pressed) if !goes_far(pressed.start, point, distance) => return,
                Some(_) => engine.pressed.take(),
                None => None,
            }
        };
        let Some(pressed) = pressed else {
            if event.cancelable() {
                event.prevent_default();
            }
            self.engine.borrow_mut().move_to(point);
            self.refresh();
            return;
        };
        // The move that starts the drag does not move the item, as in the original.
        let Pressed {
            id,
            start,
            listeners,
            mut late_listeners,
        } = pressed;
        late_listeners.extend(self.on_document("click", true, |_, event| event.stop_propagation()));
        late_listeners.extend(self.on_document("selectionchange", false, |_, _| {
            dom::clear_selection();
        }));
        dom::clear_selection();
        self.begin(&id, start, [listeners, late_listeners], None);
    }

    /// A key on an item. True when the item is held now.
    pub fn key_pressed(&self, id: &DragId, event: &KeyboardEvent, handle: &WebElement) {
        let itself = event.target().as_ref() == Some(handle.as_ref());
        let by_keyboard = self.rules.borrow().by_keyboard;
        let picks_up = by_keyboard && itself && DragKey::picks_up(&event.code());
        let node = self.node_of(id);
        let Some(node) = node.filter(|_| picks_up && !self.is_busy()) else {
            return;
        };
        let allowed = self
            .help
            .as_ref()
            .is_none_or(|help| help.reached_by_keyboard(handle));
        if !allowed {
            // The space bar would scroll the list.
            if event.code() == "Space" {
                event.prevent_default();
            }
            return;
        }
        event.prevent_default();
        dom::show_if_outside(&node, dom::drawn_rect(&node));
        let rect = dom::drawn_rect(&node);
        self.begin(
            id,
            Point::new(rect.left, rect.top),
            Default::default(),
            Some(handle.clone()),
        );
        self.listen_to_keys(id);
    }

    fn listen_to_keys(&self, id: &DragId) {
        let cancel = |drag: &Drag, _: &WebEvent| drag.finish(true);
        let held = id.clone();
        let listeners = [
            self.on_window("resize", cancel),
            self.on_document("visibilitychange", false, cancel),
            self.on_document("pointerdown", true, cancel),
            self.on_document("focusin", true, move |drag, event| {
                let node = drag.node_of(&held);
                if !node.is_some_and(|node| dom::contains(&node, event)) {
                    drag.finish(true);
                }
            }),
        ];
        self.keep_listening(listeners);
        // The key that picked the item up is still on its way to the document.
        self.after(0, move |drag| {
            drag.keep_listening([drag.on_document("keydown", false, |drag, event| {
                drag.key_while_held(event.unchecked_ref());
            })]);
        });
    }

    /// Listens until the keyboard lets go of the item. When it did already, nothing listens.
    fn keep_listening(&self, listeners: impl IntoIterator<Item = Option<Listener>>) {
        let mut engine = self.engine.borrow_mut();
        if let Some(run) = engine.run.as_mut().filter(|run| run.keyboard) {
            run.listeners.extend(listeners.into_iter().flatten());
        }
    }

    /// Escape lets go of an item the keyboard holds, and closes nothing else.
    ///
    /// It listens from the start, not from the pick-up, so it comes before the Escape of a dialog or a menu
    /// around the area. Listeners of one element are called in the order they were added.
    fn listen_to_escape(&self) {
        let listener = self.on_document("keydown", true, |drag, event| {
            let held = {
                let engine = drag.engine.borrow();
                let run = engine.run.as_ref().filter(|run| run.keyboard);
                run.map(|run| run.id.clone())
            };
            let Some(held) = held.filter(|_| is_escape(event)) else {
                return;
            };
            // With its element gone, the keyboard is at the page itself.
            let aimed = match drag.node_of(&held) {
                Some(node) => dom::contains(&node, event),
                None => dom::is_at_body(event),
            };
            if aimed {
                event.prevent_default();
                event.stop_immediate_propagation();
                drag.finish(true);
            }
        });
        *self.escape.borrow_mut() = listener;
    }

    fn node_of(&self, id: &DragId) -> Option<WebElement> {
        self.engine.borrow().items.get(id)?.node.clone()
    }

    fn key_while_held(&self, event: &KeyboardEvent) {
        let Some(key) = DragKey::from_code(&event.code()) else {
            return;
        };
        event.prevent_default();
        match key {
            DragKey::Drop => self.finish(false),
            DragKey::Cancel => self.finish(true),
            DragKey::Step(arrow) => {
                let moved = self.engine.borrow_mut().step(arrow);
                if moved {
                    self.refresh();
                }
            }
        }
    }

    fn begin(
        &self,
        id: &DragId,
        start: Point,
        [listeners, late_listeners]: [Vec<Listener>; 2],
        by_key: Option<WebElement>,
    ) {
        let (place, serial) = {
            let mut engine = self.engine.borrow_mut();
            let serial = engine.next_key();
            let Some(run) = engine.begin(id, start, by_key.is_some()) else {
                return;
            };
            run.serial = serial;
            run.listeners = listeners;
            run.late_listeners = late_listeners;
            run.focused.clone_from(&by_key);
            run.sizes = self.size_watch();
            (run.dragged, serial)
        };
        let event = self.engine.borrow().event();
        if let (Some(event), Some(on_start)) = (event, self.rules().on_start) {
            on_start.call(event);
        }
        self.announce(&DragNews::PickedUp);
        let (mut active, mut shown) = (self.active, self.shown);
        active.set(Some(id.clone()));
        let new = Shown {
            id: id.clone(),
            serial,
            place,
            keyboard: by_key.is_some(),
        };
        // A copy whose slide never started, because this drag came first, has nothing that takes it away.
        shown
            .write()
            .retain(|shown| self.motions.borrow().contains_key(&shown.serial));
        shown.write().insert(0, new);
        // The rest comes once the screen is drawn. This frame has enough to do.
        self.next_frame(Drag::watch_sizes);
        self.plan_transitions();
    }

    /// The next drawing of the overlay has it where the engine put it.
    fn show_place(&self) {
        let place = self.engine.borrow().overlay_place();
        let mut shown = self.shown;
        let known = shown.peek().first().map(|shown| shown.place);
        if let (Some(place), true) = (place, known != place) {
            shown
                .write()
                .iter_mut()
                .take(1)
                .for_each(|shown| shown.place = place);
        }
    }

    /// Writes the transitions of the items, a few in each frame.
    fn plan_transitions(&self) {
        if !self.transitions_planned.replace(true) {
            self.next_frame(|drag| {
                drag.transitions_planned.set(false);
                let more = drag.engine.borrow_mut().write_some_transitions();
                if more {
                    drag.plan_transitions();
                }
            });
        }
    }

    fn size_watch(&self) -> Option<SizeWatch> {
        let drag = self.clone();
        SizeWatch::new(move |elements| {
            drag.enter(|drag| {
                drag.engine.borrow_mut().measure_from(elements);
                drag.refresh();
            });
        })
    }

    fn overlay_watch(&self) -> Option<Resizes> {
        let drag = self.clone();
        Resizes::new(move |contents| {
            drag.enter(|drag| {
                let resize = |content| drag.engine.borrow_mut().resize_dragged(content);
                if contents.last().is_some_and(resize) {
                    drag.refresh();
                }
            });
        })
    }

    /// Reads the held item itself again when it changes size, and when something comes into or leaves an element around it.
    fn watch_source(&self) {
        let unwatched = self.engine.borrow().unwatched_source();
        let Some(element) = unwatched else {
            return;
        };
        let drag = self.clone();
        let watch = PlaceWatch::new(element, move || {
            drag.enter(|drag| {
                let is_news = drag.engine.borrow_mut().read_source();
                if is_news {
                    drag.refresh();
                }
            });
        });
        let mut engine = self.engine.borrow_mut();
        engine.keep_source_watch(watch);
        engine.read_source();
    }

    /// Watches the size of every target.
    fn watch_sizes(&self) {
        self.watch_source();
        let engine = self.engine.borrow();
        let Some(sizes) = engine.run.as_ref().and_then(|run| run.sizes.as_ref()) else {
            return;
        };
        for (_, item) in engine.items.iter().filter(|(_, item)| item.can_drop) {
            if let Some(node) = &item.node {
                sizes.watch(node);
            }
        }
    }

    /// Works out what the item is over now, draws it, and tells the screen.
    pub fn refresh(&self) {
        let rules = self.rules();
        let Some(news) = self.collide(&rules) else {
            return;
        };
        if news.other_scrollers {
            self.listen_to_scrolls();
        }
        {
            let mut engine = self.engine.borrow_mut();
            engine.draw();
            engine.scroll_at_edge(rules.auto_scroll, news.other_scrollers);
        }
        if let (Some(event), Some(on_move)) = (news.moved, rules.on_move) {
            on_move.call(event);
        }
        if let Some(event) = news.over {
            self.announce(&DragNews::Over(event.over.clone()));
            if let Some(on_over) = rules.on_over {
                on_over.call(event);
            }
        }
    }

    /// Asks the screen how far the item goes and what it is over then. `None` while nothing is held.
    fn collide(&self, rules: &Rules) -> Option<News> {
        let wanted = self.engine.borrow().wanted();
        let modified = match rules.modifier {
            Some(modifier) => {
                let asked = self.engine.borrow_mut().ask_modifier(wanted?);
                modifier.call(asked?)
            }
            None => wanted?,
        };
        let asked = self.engine.borrow_mut().ask_collision(modified);
        let collisions = rules.collision.call(asked?);
        self.engine.borrow_mut().take(collisions)
    }

    /// One refresh in the next frame, however many events ask for it.
    pub fn plan_refresh(&self) {
        if !self.refresh_planned.replace(true) {
            self.next_frame(|drag| {
                drag.refresh_planned.set(false);
                let other_targets = drag.engine.borrow_mut().take_targets_changed();
                if other_targets {
                    drag.engine.borrow_mut().measure();
                    drag.watch_sizes();
                }
                drag.refresh();
            });
        }
    }

    fn listen_to_scrolls(&self) {
        let scrollers = self.engine.borrow().scrollers();
        let listeners = scrollers
            .iter()
            .filter_map(|scroller| {
                let drag = self.clone();
                Listener::on_scroll(scroller, move |_| drag.plan_refresh())
            })
            .collect();
        if let Some(run) = self.engine.borrow_mut().run.as_mut() {
            run.scroll_listeners = listeners;
        }
    }

    /// Lets go of a press or of an item.
    pub fn finish(&self, cancelled: bool) {
        let pressed = self.engine.borrow_mut().pressed.take();
        if let Some(pressed) = pressed {
            dom::after(50, move || drop(pressed.late_listeners));
            return;
        }
        let event = self.engine.borrow().event();
        let ended = self.engine.borrow_mut().finish();
        let (Some(event), Some(run)) = (event, ended) else {
            return;
        };
        let event_over = event.over.as_ref().map(|over| over.id.clone());
        drop(run.listeners);
        // The click that follows the drop still has to be stopped.
        dom::after(50, move || drop(run.late_listeners));
        self.announce(&if cancelled {
            DragNews::Cancelled
        } else {
            DragNews::Dropped(event.over.clone())
        });
        let rules = self.rules();
        let handler = if cancelled {
            rules.on_cancel
        } else {
            rules.on_end
        };
        if let Some(handler) = handler {
            handler.call(event);
        }
        if !cancelled {
            self.engine.borrow_mut().take_transforms();
        }
        self.engine
            .borrow()
            .redraw([Some(&run.id), event_over.as_ref()]);
        let (mut active, mut dropped) = (self.active, self.dropped);
        active.set(None);
        dropped.set(Some(run.id));
    }

    /// After the screen has drawn the result of a drop.
    fn settle(&self) {
        let ended = self.engine.borrow_mut().settle();
        let Some(ended) = ended else {
            return;
        };
        self.plan_transitions();
        self.after(200, |drag| {
            drag.engine.borrow_mut().end_slides();
            drag.plan_transitions();
        });
        // An element that moves in the page loses the keyboard. React gives it back after each drawing, when the element
        // is still there, and Dioxus does not. What a drop opened may have the keyboard by now, and keeps it.
        if let Some(held) = &ended.held_focus {
            dom::focus_if_none(held);
        }
        if let Some(focused) = &ended.focused
            && !dom::has_focus(focused)
        {
            self.give_focus_back(&ended.id);
        }
        self.start_motion(&ended.id, ended.serial);
    }

    fn give_focus_back(&self, id: &DragId) {
        let id = id.clone();
        self.next_frame(move |drag| {
            // The original's screens name no handle to the library, so it looks for one in the whole item.
            drag.node_of(&id).as_ref().map(dom::focus_first);
        });
    }

    fn start_motion(&self, id: &DragId, serial: usize) {
        if !slides_home(serial, self.motions.borrow().keys().copied()) {
            self.engine.borrow_mut().overlay = None;
            self.end_motion(serial);
            return;
        }
        let motion = self.rules().drop_motion;
        let motion = motion.map_or(DropMotion::default(), |motion| motion.call(id.clone()));
        // It brings the item into view, also when nothing slides to it.
        let slide = self.engine.borrow_mut().slide_home(id);
        let Some((overlay, node, from, to)) = slide.filter(|_| motion == DropMotion::Slide) else {
            self.end_motion(serial);
            return;
        };
        let opacity = dom::style_of(&node).get_property_value("opacity");
        let opacity = opacity.unwrap_or_default();
        dom::set_style(&node, "opacity", Some("0"));
        self.motions
            .borrow_mut()
            .insert(serial, Motion { node, opacity });
        let drag = self.clone();
        dom::slide(&overlay, &from, &to, move || {
            drag.enter(|drag| drag.end_motion(serial));
        });
    }

    /// Takes the overlay away and shows the item itself again.
    fn end_motion(&self, serial: usize) {
        let motion = self.motions.borrow_mut().remove(&serial);
        if let Some(Motion { node, opacity }) = motion {
            dom::set_style(
                &node,
                "opacity",
                (!opacity.is_empty()).then_some(opacity.as_str()),
            );
        }
        let mut shown = self.shown;
        shown.write().retain(|shown| shown.serial != serial);
    }

    fn announce(&self, news: &DragNews) {
        if let Some(help) = &self.help {
            let mut announcement = self.announcement;
            announcement.set(help.announce(news));
        }
    }
}

/// Whether the copy of the item that was just dropped slides home. `sliding` are the copies that slide already.
fn slides_home(newest: usize, sliding: impl IntoIterator<Item = usize>) -> bool {
    sliding.into_iter().all(|copy| copy == newest)
}

fn is_escape(event: &WebEvent) -> bool {
    let event = event.dyn_ref::<KeyboardEvent>();
    event.is_some_and(|event| event.code() == "Escape")
}

/// The part of a screen in which items are dragged.
#[component]
pub fn DragArea(
    collision: Callback<CollisionInput, Vec<Collision>>,
    /// How many pixels the pointer has to go before a press is a drag.
    press_distance: f64,
    /// Whether the keys can pick an item up.
    #[props(default = true)]
    by_keyboard: bool,
    modifier: Option<Callback<ModifierInput, Point>>,
    #[props(default)] auto_scroll: AutoScroll,
    /// Asked at the drop, for the overlay.
    drop_motion: Option<Callback<DragId, DropMotion>>,
    on_start: Option<EventHandler<DragEvent>>,
    on_move: Option<EventHandler<DragEvent>>,
    on_over: Option<EventHandler<DragEvent>>,
    on_end: Option<EventHandler<DragEvent>>,
    on_cancel: Option<EventHandler<DragEvent>>,
    children: Element,
) -> Element {
    let rules = Rules {
        collision,
        modifier,
        auto_scroll,
        press_distance,
        by_keyboard,
        drop_motion,
        on_start,
        on_move,
        on_over,
        on_end,
        on_cancel,
    };
    let drag = use_hook(|| Drag::new(rules.clone()));
    *drag.rules.borrow_mut() = rules;
    use_context_provider(|| AreaContext(Some(drag.clone())));
    use_context_provider(|| ListContext(None));

    // The screen may have changed for the drag, so the targets are read again once it is drawn.
    use_effect({
        let drag = drag.clone();
        move || {
            // What the screen's own functions read below starts this again, and a drag begins only once.
            if drag.active.read().is_some() && drag.engine.borrow_mut().is_first_drawing() {
                {
                    let mut engine = drag.engine.borrow_mut();
                    engine.source_drawn();
                    engine.measure();
                }
                drag.show_place();
                drag.listen_to_scrolls();
                drag.watch_source();
                drag.refresh();
            }
        }
    });
    use_effect({
        let drag = drag.clone();
        move || {
            let mut dropped = drag.dropped;
            if dropped.read().is_some() {
                dropped.set(None);
                drag.settle();
            }
        }
    });
    use_drop({
        let drag = drag.clone();
        move || drag.close()
    });

    let instructions = drag.help.as_ref().map(|help| help.instructions());
    let announcement = drag.announcement;
    rsx! {
        {children}
        if let Some(instructions) = instructions {
            div { id: drag.instructions_id(), display: "none", {instructions} }
            div {
                id: "DndLiveRegion-{drag.number}",
                style: "position: fixed; top: 0; left: 0; width: 1px; height: 1px; margin: -1px; border: 0; padding: 0; overflow: hidden; clip: rect(0 0 0 0); clip-path: inset(100%); white-space: nowrap;",
                role: "status",
                "aria-live": "assertive",
                "aria-atomic": "true",
                {announcement}
            }
        }
    }
}

/// Items that make room for each other. It draws nothing itself.
#[component]
pub fn SortableList(items: Vec<DragId>, direction: Direction, children: Element) -> Element {
    let drag = use_hook(|| try_consume_context::<AreaContext>().and_then(|context| context.0));
    let number = use_hook(|| {
        drag.as_ref()
            .map_or(0, |drag| drag.engine.borrow_mut().next_key())
    });
    use_context_provider(|| ListContext(Some(number)));
    let before = use_hook(|| Rc::new(RefCell::new(None::<Rc<Vec<DragId>>>)));

    if let Some(drag) = &drag {
        let mut engine = drag.engine.borrow_mut();
        let known = engine.lists.get(&number).map(|list| list.items.clone());
        if known.as_deref() != Some(&items) {
            *before.borrow_mut() = known;
            engine.note_focus();
        }
        let items = Rc::new(items);
        engine.lists.insert(number, List { direction, items });
    }
    dioxus::core::queue_effect({
        let drag = drag.clone();
        move || {
            let (Some(drag), Some(before)) = (&drag, before.borrow_mut().take()) else {
                return;
            };
            let held = drag.engine.borrow().run.is_some();
            if held {
                drag.engine.borrow_mut().list_changed(number, &before);
                let focus = drag.engine.borrow_mut().take_focus();
                if let Some(focus) = focus {
                    dom::focus_if_none(&focus);
                }
                drag.plan_transitions();
                drag.watch_sizes();
                drag.refresh();
            }
        }
    });
    use_drop(move || {
        if let Some(drag) = &drag {
            drag.engine.borrow_mut().lists.remove(&number);
        }
    });
    rsx! {
        {children}
    }
}

/// The copy of the held item that follows the pointer. Without one, the item itself moves.
#[component]
pub fn DragOverlay(
    content: Callback<DragId, Element>,
    pointer_events: Option<&'static str>,
    will_change: Option<&'static str>,
) -> Element {
    let drag = use_hook(|| try_consume_context::<AreaContext>().and_then(|context| context.0));
    use_context_provider(|| AreaContext(None));
    use_context_provider(|| ListContext(None));
    let Some(drag) = drag else {
        return rsx! {};
    };
    let shown = drag.shown.read().clone();
    rsx! {
        for shown in shown {
            div {
                key: "{shown.serial}",
                position: "fixed",
                touch_action: "none",
                z_index: "999",
                pointer_events,
                will_change,
                width: "{shown.place.width}px",
                height: "{shown.place.height}px",
                top: "{shown.place.top}px",
                left: "{shown.place.left}px",
                transform: transform_text(Point::default()),
                transition: if shown.keyboard { "transform 250ms ease" },
                onmounted: {
                    let drag = drag.clone();
                    move |event: MountedEvent| {
                        let (overlay, sizes) = (event.downcast::<WebElement>(), drag.overlay_watch());
                        drag.engine.borrow_mut().show_overlay(overlay.cloned(), sizes);
                        // The effect of the area comes after this. It reads the targets and works out the rest.
                    }
                },
                {content.call(shown.id.clone())}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::slides_home;

    /// `AnimationManager` of `@dnd-kit/core` holds one copy that goes away. While it has one it takes no other, so the
    /// copy of a second drop is gone at once.
    #[test]
    fn a_second_drop_shows_no_second_copy() {
        assert!(slides_home(1, []));
        assert!(!slides_home(2, [1]));
    }
}
