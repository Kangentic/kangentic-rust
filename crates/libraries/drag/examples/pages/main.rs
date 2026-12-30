//! Lists to sort by mouse and by keyboard. `examples/original/` draws the same ones with dnd-kit, from the same `scenes.json`.

mod focus;
mod scene;

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_drag::collision::{
    closest_center, closest_corners, pointer_within, rect_intersection,
};
use kangentic_drag::sorting::array_move;
use kangentic_drag::{
    AutoScroll, Collision, CollisionInput, Direction, DragArea, DragEvent, DragHelp, DragId,
    DragItemOptions, DragNews, DragOverlay, DropMotion, ModifierInput, MoveStyle, Over, Point,
    Rect, SortableList, provide_drag_help, use_drag_item,
};
use kangentic_page::faults::{Faults, provide_faults};
use kangentic_page_counters as _;
use serde_json::{Value, json};
use wasm_bindgen::{JsCast, JsValue};

use focus::FocusWay;
use scene::{Item, List, Scene, State, scenes};

fn main() {
    dioxus::launch(Page);
}

/// Keeps a value on the page's `window`, where a test reads it.
fn keep(name: &str, value: &JsValue) {
    if let Some(window) = web_sys::window() {
        let _ = js_sys::Reflect::set(&window, &name.into(), value);
    }
}

fn to_page(value: &Value) -> JsValue {
    js_sys::JSON::parse(&value.to_string()).unwrap_or(JsValue::NULL)
}

/// What the page was told, the last one of each run of moves alone.
fn hear(news: &Value) {
    let known = web_sys::window()
        .and_then(|window| js_sys::Reflect::get(&window, &"heard".into()).ok())
        .and_then(|heard| heard.dyn_into::<js_sys::Array>().ok());
    let heard = known.unwrap_or_default();
    let name_of = |news: JsValue| {
        js_sys::Reflect::get(&news, &"news".into())
            .ok()?
            .as_string()
    };
    let is_move = |name: Option<&str>| name == Some("move");
    let last = name_of(heard.get(heard.length().saturating_sub(1)));
    if heard.length() > 0 && is_move(last.as_deref()) && is_move(news["news"].as_str()) {
        heard.pop();
    }
    heard.push(&to_page(news));
    keep("heard", &heard);
}

fn hear_event(news: &str, event: &DragEvent) {
    let place = |over: &Over| {
        let place = over.place.as_ref();
        place.map(|place| json!({ "index": place.index, "total": place.total }))
    };
    let over = event.over.as_ref().map(
        |over| json!({ "id": &*over.id, "kind": over.kind, "rect": over.rect, "place": place(over) }),
    );
    let collisions: Vec<&str> = event.collisions.iter().map(|found| &*found.id).collect();
    hear(&json!({
        "news": news,
        "id": &*event.active.id,
        "kind": event.active.kind,
        "pickedUp": event.active.picked_up,
        "now": event.active.now,
        "over": over,
        "collisions": collisions,
        "by": event.by,
    }));
}

struct Help(FocusWay);

fn spot(over: Option<&Over>) -> String {
    match over.map(|over| over.place) {
        None => "over nothing".to_owned(),
        Some(None) => "over an area".to_owned(),
        Some(Some(place)) => format!("at {} of {}", place.index + 1, place.total),
    }
}

impl DragHelp for Help {
    fn instructions(&self) -> String {
        "Press space to pick up.".to_owned()
    }

    fn role_description(&self) -> String {
        "sortable".to_owned()
    }

    fn announce(&self, news: &DragNews) -> String {
        match news {
            DragNews::PickedUp => "Picked up.".to_owned(),
            DragNews::Over(over) => format!("Moved {}.", spot(over.as_ref())),
            DragNews::Dropped(over) => format!("Dropped {}.", spot(over.as_ref())),
            DragNews::Cancelled => "Cancelled.".to_owned(),
        }
    }

    fn reached_by_keyboard(&self, element: &web_sys::Element) -> bool {
        self.0.was_by_keyboard(element)
    }
}

/// The browser works out where everything is, for the styles of this moment.
fn read_page() {
    let body = web_sys::window().and_then(|window| window.document()?.body());
    if let Some(body) = body {
        body.get_bounding_client_rect();
    }
}

fn collision(scene: &Scene, input: &CollisionInput) -> Vec<Collision> {
    match scene.collision.as_deref() {
        Some("corners") => closest_corners(input),
        Some("pointer") => pointer_within(input),
        Some("covers") => rect_intersection(input),
        _ => closest_center(input),
    }
}

fn modified(name: &str, input: &ModifierInput) -> Point {
    keep(
        "asked",
        &to_page(&json!({
            "id": &*input.active,
            "by": input.by,
            "dragged": input.dragged,
            "container": input.container,
            "scrollers": input.scrollers,
            "window": input.window,
        })),
    );
    let edge: Option<Rect> = match name {
        "container" => input.container,
        "scroller" => input.scrollers.first().copied(),
        "window" => Some(input.window),
        "upright" => return Point::new(0.0, input.by.y),
        _ => None,
    };
    let Some(edge) = edge else {
        return input.by;
    };
    let (low, high) = (
        edge.top - input.dragged.top,
        edge.bottom() - input.dragged.bottom(),
    );
    Point::new(0.0, input.by.y.max(low).min(high))
}

#[component]
fn Row(item: Item, is_across: bool, move_style: MoveStyle, has_grip: bool) -> Element {
    let is = |name: &str| item.traits.iter().any(|known| known == name);
    let mut options = DragItemOptions::sortable(item.id.as_str());
    options.kind = Some("item");
    options.can_drag = !is("locked") && !is("fixed");
    options.can_drop = !is("locked") && !is("closed");
    options.move_style = move_style;
    let row = use_drag_item(options);
    let size = format!("{}px", item.size);
    rsx! {
        div {
            class: "item",
            "data-id": "{item.id}",
            "data-over": "{row.is_over()}",
            width: is_across.then(|| size.clone()),
            height: (!is_across).then_some(size),
            opacity: if row.is_dragging() { "0.4" } else { "1" },
            ..if has_grip { row.node() } else { row.whole() },
            if is("button") {
                button { r#type: "button", tabindex: "0", "b" }
            }
            if is("refuses") {
                button {
                    r#type: "button",
                    class: "refuses",
                    onpointerdown: |event| event.prevent_default(),
                    "r"
                }
            }
            if has_grip {
                div { class: "grip", ..row.handle(), "::" }
            }
            {item.id.clone()}
            if is("area") {
                InnerArea {}
            }
        }
    }
}

/// An area of its own in an item of another one. Only the outer one tells what it hears.
#[component]
fn InnerArea() -> Element {
    let mut items = use_signal(|| vec!["x".to_owned(), "y".to_owned()]);
    let place = move |id: &str| items.read().iter().position(|item| item == id);
    rsx! {
        DragArea {
            collision: |input| closest_center(&input),
            press_distance: 5.0,
            on_end: move |event: DragEvent| {
                let to = event.over.and_then(|over| place(&over.id));
                if let (Some(from), Some(to)) = (place(&event.active.id), to) {
                    let moved = array_move(&items.peek(), from, to);
                    items.set(moved);
                }
            },
            SortableList {
                items: items().iter().map(|id| id.as_str().into()).collect::<Vec<DragId>>(),
                direction: Direction::Vertical,
                for id in items() {
                    Row {
                        key: "{id}",
                        item: Item::from(format!("{id}:40").as_str()),
                        is_across: false,
                        move_style: MoveStyle::Plain,
                        has_grip: false,
                    }
                }
            }
        }
    }
}

#[component]
fn Rows(list: List, scene: Rc<Scene>) -> Element {
    let ids: Vec<DragId> = list
        .items
        .iter()
        .map(|item| item.id.as_str().into())
        .collect();
    let direction = if list.is_across {
        Direction::Horizontal
    } else {
        Direction::Vertical
    };
    rsx! {
        SortableList { items: ids, direction,
            for item in list.items {
                Row {
                    key: "{item.key}",
                    item,
                    is_across: list.is_across,
                    move_style: scene.move_style(),
                    has_grip: scene.grips,
                }
            }
        }
    }
}

#[component]
fn TargetList(list: List, scene: Rc<Scene>) -> Element {
    let mut options = DragItemOptions::target(list.id.as_str());
    options.kind = Some("list");
    let target = use_drag_item(options);
    rsx! {
        div {
            class: if list.is_across { "list across" } else { "list" },
            "data-list": "{list.id}",
            "data-over": "{target.is_over()}",
            style: "{list.style}",
            ..target.node(),
            Rows { list: list.clone(), scene }
        }
    }
}

#[component]
fn AnyList(list: List, scene: Rc<Scene>) -> Element {
    if scene.targets {
        return rsx! {
            TargetList { list, scene }
        };
    }
    rsx! {
        div {
            class: if list.is_across { "list across" } else { "list" },
            "data-list": "{list.id}",
            style: "{list.style}",
            Rows { list: list.clone(), scene }
        }
    }
}

#[component]
fn Column(list: List, scene: Rc<Scene>) -> Element {
    let id = format!("column:{}", list.id);
    let mut options = DragItemOptions::sortable(id.as_str());
    options.kind = Some("column");
    options.move_style = MoveStyle::Exact;
    let column = use_drag_item(options);
    let is_whole = scene.columns.as_deref() == Some("whole");
    rsx! {
        div {
            class: "column",
            "data-id": "{id}",
            "data-over": "{column.is_over()}",
            opacity: if column.is_dragging() { "0.5" } else { "1" },
            ..if is_whole { column.whole() } else { column.node() },
            div { class: "head",
                if !is_whole {
                    div { class: "grip", ..column.handle(), "::" }
                }
            }
            AnyList { list, scene }
        }
    }
}

fn copied(id: &str, width: &str, height: &str) -> Element {
    rsx! {
        div { class: "copy", width: "{width}", height: "{height}", "{id}" }
    }
}

fn overlay(kind: &str, id: &str, copy: &(String, String)) -> Element {
    match kind {
        "two" => rsx! {
            {copied(id, "50%", "50%")}
            {copied(id, "50%", "50%")}
        },
        "drawing" => rsx! {
            svg { width: "30", height: "30",
                rect { width: "30", height: "30" }
            }
        },
        "item" => rsx! {
            Row {
                item: Item::from(format!("{id}:30").as_str()),
                is_across: false,
                move_style: MoveStyle::Plain,
                has_grip: false,
            }
        },
        _ => copied(id, &copy.0, &copy.1),
    }
}

#[component]
fn Stage(scene: Rc<Scene>) -> Element {
    let mut state = use_signal(|| State::from(&*scene));
    let State {
        frame,
        above,
        copy,
        lists,
    } = state();
    let columns: Vec<DragId> = lists
        .iter()
        .map(|list| format!("column:{}", list.id).into())
        .collect();
    let (for_start, for_end) = (scene.clone(), scene.clone());
    let (for_collision, for_modifier) = (scene.clone(), scene.clone());
    let modifier = use_callback(move |input: ModifierInput| {
        modified(for_modifier.modifier.as_deref().unwrap_or_default(), &input)
    });
    let drop_motion = use_callback(|_: DragId| DropMotion::Hide);
    let content = {
        let kind = scene.overlay.clone().unwrap_or_default();
        move |id: DragId| overlay(&kind, &id, &copy)
    };
    rsx! {
        input {
            id: "tell",
            oninput: move |event| state.write().change(&event.value()),
        }
        div { class: "frame", style: "{frame}",
            div { height: "{above}px" }
            DragArea {
                collision: move |input| {
                    // As a screen that reads its own state to decide.
                    let _ = state.read();
                    collision(&for_collision, &input)
                },
                press_distance: scene.distance.unwrap_or(5.0),
                by_keyboard: !scene.mouse_only,
                modifier: scene.modifier.is_some().then_some(modifier),
                auto_scroll: scene.scroll.as_ref().map_or(AutoScroll::default(), scene::Scroll::settings),
                drop_motion: scene.hides.then_some(drop_motion),
                on_start: move |event: DragEvent| {
                    hear(&json!({ "news": "start", "id": &*event.active.id, "kind": event.active.kind }));
                    if let Some(line) = &for_start.on_start {
                        state.write().change(line);
                    }
                },
                on_move: |event| hear_event("move", &event),
                on_over: |event| hear_event("over", &event),
                on_cancel: |event| hear_event("cancel", &event),
                on_end: move |event: DragEvent| {
                    hear_event("end", &event);
                    if let Some(over) = event.over.filter(|_| !for_end.stays) {
                        state.write().dropped(&event.active.id, &over.id);
                    }
                    match for_end.on_end.as_deref() {
                        Some("read") => read_page(),
                        Some(line) => state.write().change(line),
                        None => {}
                    }
                },
                if scene.columns.is_some() {
                    SortableList { items: columns, direction: Direction::Horizontal,
                        div { class: "columns",
                            for list in lists {
                                Column { key: "{list.id}", list, scene: scene.clone() }
                            }
                        }
                    }
                } else {
                    div { class: "columns",
                        for list in lists {
                            AnyList { key: "{list.id}", list, scene: scene.clone() }
                        }
                    }
                }
                if scene.overlay.is_some() {
                    DragOverlay { content, pointer_events: "none", will_change: "transform" }
                }
            }
        }
    }
}

#[component]
fn Page() -> Element {
    provide_drag_help(use_hook(|| Rc::new(Help(FocusWay::follow()))));
    // A test fails on an error it did not expect, so no drag can tell a fault unseen.
    provide_faults(Faults::new(|part, fault| {
        web_sys::console::error_1(&format!("fault {part} {fault}").into());
    }));
    let scenes = use_hook(|| Rc::new(scenes()));
    let mut name = use_signal(String::new);
    let scene = scenes.get(&*name.read()).cloned();
    use_hook(|| keep("heard", &js_sys::Array::new()));
    rsx! {
        style { {include_str!("../styles.css")} }
        div { id: "controls",
            select { id: "scene", onchange: move |event| name.set(event.value()),
                option { value: "", "none" }
                for known in scenes.keys() {
                    option { key: "{known}", value: "{known}", "{known}" }
                }
            }
        }
        // One element for each scene, so a new scene is a new area.
        for (known , scene) in scene.map(|scene| (name(), scene)) {
            Stage { key: "{known}", scene }
        }
    }
}
