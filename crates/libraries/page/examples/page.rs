//! What this crate stands in for, one scene for each part of it, with hidden buttons that a test presses by script.
//! `examples/original/main.tsx` is the same page in React. What happens is written down in `data-told` of the page.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_page::effects::{use_effect_after_children, use_effect_on};
use kangentic_page::page::{
    self, ElementRef, Frame, Listener, SizeWatch, Timeout, WebEvent, use_document_bubble,
    use_document_capture, use_element_ref, use_escape, use_outside_press, use_selection_change,
};
use kangentic_page::{Subscription, page_timers};
use kangentic_page_counters as _;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::Closure;

const STYLES: &str = "
body { margin: 0; }
#scroller, #other { width: 200px; height: 100px; overflow: auto; }
#scroller > div, #other > div { width: 600px; height: 400px; }
.item { height: 40px; }
#box { box-sizing: content-box; width: 80px; height: 30px; padding: 5px; border: 2px solid; }
#box.tall { height: 70.5px; }
#spins { width: 10px; height: 10px; animation: turn 9s linear infinite, fade 7s linear infinite; }
@keyframes turn { to { transform: rotate(360deg); } }
@keyframes fade { to { opacity: 0.5; } }
@keyframes once { to { opacity: 0.9; } }
#hears.moving { animation: once 1ms; }
textarea { width: 300px; height: 50px; font: 16px monospace; }
";

const TEXT: &str = "first line\nsecond line\nthe third one";

const CONTROLS: [&str; 44] = [
    "first",
    "second",
    "both-of-them",
    "draw-again",
    "own",
    "family",
    "echo",
    "leaving",
    "arriving",
    "events",
    "a-menu",
    "fields",
    "things",
    "nothing",
    "size",
    "clock",
    "keep",
    "focused",
    "focus-field",
    "unselectable",
    "selectable",
    "is-unselectable",
    "later",
    "number",
    "by-number",
    "call-off",
    "frame",
    "call-off-frame",
    "next-frame",
    "ticks",
    "watch",
    "watch-any",
    "watch-none",
    "tall",
    "once",
    "hold-wheel",
    "free-wheel",
    "hear-window",
    "items",
    "offsets",
    "scroll-like",
    "nearest",
    "together",
    "reload",
];

fn main() {
    dioxus::launch(Page);
}

fn told(words: &str) {
    let root = page::document().and_then(|document| document.document_element());
    if let Some(root) = root {
        let before = root.get_attribute("data-told").unwrap_or_default();
        // Fails only for a name that is none.
        let _ = root.set_attribute("data-told", &format!("{before}{words}\n"));
    }
}

fn find(id: &str) -> Option<web_sys::Element> {
    page::document()?.get_element_by_id(id)
}

/// Says when an effect starts and when it ends.
fn effect(name: &'static str) -> impl FnOnce(&String) -> Subscription {
    move |of| {
        told(&format!("{name} starts {of}"));
        let of = of.clone();
        Subscription::new(move || told(&format!("{name} ends {of}")))
    }
}

#[component]
fn Own(first: i32, second: i32) -> Element {
    use_effect_on(first.to_string(), effect("first"));
    use_effect_on(second.to_string(), effect("second"));
    use_effect_on(format!("{first} {second}"), effect("both"));
    VNode::empty()
}

#[component]
fn Inner(count: i32) -> Element {
    use_effect_on(count.to_string(), effect("inner"));
    VNode::empty()
}

#[component]
fn Outer(count: i32) -> Element {
    use_effect_after_children(count.to_string(), effect("outer"));
    rsx! {
        Inner { count }
        Inner { count: count + 100 }
    }
}

/// Its effect changes what it is drawn with, while the effect of the next one still waits.
#[component]
fn Echoing(count: i32) -> Element {
    let mut echo = use_signal(|| 0);
    use_effect_on(format!("{count} {echo}"), effect("echoing"));
    use_effect_on(count, move |count| echo.set(*count));
    VNode::empty()
}

#[component]
fn Leaving() -> Element {
    use_drop(|| {
        page::after_this(|| {
            let next = find("arriving").map_or("missing", |_| "there");
            told(&format!("left, and the next one is {next}"));
        });
    });
    rsx! {
        i { id: "leaving" }
    }
}

#[component]
fn Arriving() -> Element {
    use_effect_on((), |()| told("arrived"));
    rsx! {
        i { id: "arriving" }
    }
}

fn hear<Data: 'static>(name: &str) -> impl FnMut(Event<Data>) + 'static
where
    Event<Data>: WebEvent,
{
    let name = name.to_owned();
    move |event| {
        let class = event.web().map(|event| event.constructor().name());
        told(&format!(
            "{name} {}",
            class.map(String::from).unwrap_or_default()
        ));
    }
}

#[component]
fn Heard() -> Element {
    let mut clicks = use_signal(|| 0);
    let mut native = use_signal(|| None::<Listener>);
    use_document_capture(true, "click", move |_| {
        told("document first");
        clicks += 1;
    });
    use_document_bubble(true, "click", |event| {
        let is_within = find("hears").is_some_and(|element| page::is_within(&event, &element));
        told(&format!("document, within {is_within}"));
    });
    rsx! {
        output { id: "clicks", "{clicks}" }
        div {
            id: "outer",
            onclick: |_| told("outer"),
            onmousedown: |event| told(&format!("prevented {}", page::is_prevented(&event))),
            button {
                r#type: "button",
                id: "stops",
                onclick: |event| {
                    page::stop(&event);
                    told("stops");
                },
                "stops"
            }
            button { r#type: "button", id: "passes", onclick: |_| told("passes"), "passes" }
            button {
                r#type: "button",
                id: "prevents",
                onmousedown: |event| event.prevent_default(),
                "prevents"
            }
            button {
                r#type: "button",
                id: "native",
                onmounted: move |event| {
                    let listener = page::mounted(&event).map(|button| {
                        Listener::bubble(&button, "mousedown", |event| event.prevent_default())
                    });
                    native.set(listener);
                },
                "native"
            }
        }
        div {
            id: "hears",
            tabindex: "0",
            draggable: "true",
            onanimationstart: hear("animationstart"),
            onpaste: hear("paste"),
            ondragstart: hear("dragstart"),
            onfocus: hear("focus"),
            oninput: hear("input"),
            onkeydown: hear("keydown"),
            onmousedown: hear("mousedown"),
            onpointerdown: hear("pointerdown"),
            onwheel: hear("wheel"),
            b { id: "inside", "hears" }
            input { id: "typed" }
        }
    }
}

#[component]
fn Menu() -> Element {
    let mut is_open = use_signal(|| false);
    let menu = use_element_ref();
    let button = use_element_ref();
    use_outside_press(is_open(), [&menu, &button], move || {
        told("outside");
        is_open.set(false);
    });
    use_escape(is_open(), move |_| {
        told("escape");
        is_open.set(false);
    });
    rsx! {
        button {
            r#type: "button",
            id: "opens",
            onmounted: move |event| button.keep(&event),
            onclick: move |_| is_open.set(true),
            b { id: "label", "opens" }
        }
        if is_open() {
            div { id: "menu", onmounted: move |event| menu.keep(&event),
                span { id: "entry", "entry" }
            }
        }
    }
}

#[component]
fn Fields() -> Element {
    let mut text = use_signal(|| TEXT.to_owned());
    let area = use_element_ref();
    use_selection_change(&area, {
        let area = area.clone();
        move || {
            let area = area.get().and_then(|area| area.dyn_into().ok());
            if let Some(area) = area {
                let area: web_sys::HtmlTextAreaElement = area;
                let start = area.selection_start().ok().flatten().unwrap_or_default();
                let end = area.selection_end().ok().flatten().unwrap_or_default();
                told(&format!("selected {start} {end}"));
            }
        }
    });
    rsx! {
        textarea {
            id: "area",
            onmounted: move |event| area.keep_text_area(&event),
            value: "{text}",
            oninput: move |event| text.set(event.value()),
        }
        input { id: "field" }
    }
}

/// What a page keeps while it waits for something.
#[derive(Default)]
struct Waits {
    timer: Option<Timeout>,
    frame: Option<Frame>,
    watch: Option<SizeWatch>,
    once: Option<Listener>,
    wheel: Option<Listener>,
    window: Option<Listener>,
}

/// An interval that ends itself, as `setInterval` and `clearInterval` do.
fn tick() {
    let id = Rc::new(RefCell::new(0.0));
    let own = Rc::clone(&id);
    let mut ticks = 0;
    let call = Closure::<dyn FnMut()>::new(move || {
        ticks += 1;
        told(&format!("tick {ticks}"));
        if ticks == 3 {
            page_timers::clear_interval(*own.borrow());
        }
    });
    let call = call.into_js_value();
    id.replace(page_timers::set_interval(call.unchecked_ref(), 10));
}

/// The controls that ask the page and draw nothing.
fn ask(name: &str, waits: &Rc<RefCell<Waits>>) -> Option<()> {
    match name {
        "size" => {
            let (width, height) = page::window_size();
            told(&format!("window {width} {height}"));
        }
        "clock" => {
            let clock = page::window()?.performance()?;
            let is_right = (page::now() - clock.now()).abs() < 50.0;
            told(&format!("right {is_right}"));
        }
        "keep" => {
            let kept = ElementRef::default();
            kept.set(find("box"));
            told(&format!("kept {}", kept.get()?.id()));
        }
        "focused" => {
            let focused = page::focused()?;
            let id = Some(focused.id()).filter(|id| !id.is_empty());
            told(&format!(
                "focused {}",
                id.unwrap_or_else(|| focused.tag_name())
            ));
        }
        "focus-field" => page::focus(&find("field")?),
        "unselectable" => page::set_body_user_select("none"),
        "selectable" => page::set_body_user_select(""),
        "is-unselectable" => {
            told(&format!("unselectable {}", page::is_body_unselectable()));
        }
        "later" => waits.borrow_mut().timer = Timeout::new(30, || told("rang")),
        "number" => {
            let has_number = waits.borrow().timer.as_ref()?.id() > 0;
            told(&format!("a number {has_number}"));
        }
        "by-number" => {
            let number = waits.borrow().timer.as_ref()?.id();
            page::window()?.clear_timeout_with_handle(number.try_into().ok()?);
        }
        "call-off" => waits.borrow_mut().timer = None,
        "frame" => waits.borrow_mut().frame = Frame::new(|| told("frame")),
        "call-off-frame" => waits.borrow_mut().frame = None,
        "next-frame" => page::next_frame(|| told("next frame")),
        "ticks" => tick(),
        "watch" => {
            let watch = SizeWatch::of_each(|resized| {
                let sizes = resized
                    .iter()
                    .map(|one| format!(" {}={}", one.element.id(), one.height));
                told(&format!("sizes{}", sizes.collect::<String>()));
            })?;
            watch.watch(&find("box")?);
            watch.watch(&find("scroller")?);
            waits.borrow_mut().watch = Some(watch);
        }
        "watch-any" => {
            let watch = SizeWatch::new(|| told("a size changed"))?;
            watch.watch(&find("box")?);
            waits.borrow_mut().watch = Some(watch);
        }
        "watch-none" => waits.borrow_mut().watch = None,
        "once" => {
            let window = page::window()?;
            let own = Rc::clone(waits);
            let listener = Listener::bubble(&window, "ping", move |_| {
                let listener = own.borrow_mut().once.take();
                drop(listener);
                told("once");
            });
            waits.borrow_mut().once = Some(listener);
        }
        "hold-wheel" => {
            let window = page::window()?;
            let listener = Listener::bubble(&window, "wheel", |event| event.prevent_default());
            waits.borrow_mut().wheel = Some(listener);
        }
        "free-wheel" => waits.borrow_mut().wheel = None,
        "hear-window" => {
            let window = page::window()?;
            let listener = Listener::capture(&window, "ping", |event| {
                let is_within = page::document()
                    .and_then(|document| document.document_element())
                    .is_some_and(|root| page::is_within(&event, &root));
                told(&format!("within {is_within}"));
            });
            waits.borrow_mut().window = Some(listener);
        }
        "items" => {
            let items = page::all_in(&find("scroller")?, ".item");
            let items = items.iter().map(|item| format!(" {}", item.id()));
            told(&format!("items{}", items.collect::<String>()));
        }
        "offsets" => {
            let offsets = ["scroller", "other"].into_iter().filter_map(find);
            let offsets = offsets.flat_map(|element| {
                ["scrollTop", "scrollLeft"].map(|name| page::scroll_offset(&element, name))
            });
            let offsets = offsets.map(|offset| format!(" {offset}"));
            told(&format!("offsets{}", offsets.collect::<String>()));
        }
        "scroll-like" => page::scroll_like(&find("other")?, &find("scroller")?),
        "nearest" => page::scroll_to_nearest(&find("item-5")?),
        "together" => page::start_animations_together(&find("spins")?),
        _ => page::reload(),
    }
    Some(())
}

#[component]
fn Page() -> Element {
    let mut first = use_signal(|| 1);
    let mut second = use_signal(|| 1);
    let mut drawn = use_signal(|| 0);
    let mut shown = use_signal(|| "");
    let mut is_tall = use_signal(|| false);
    let waits = use_hook(|| Rc::new(RefCell::new(Waits::default())));
    let control = use_callback(move |name: &'static str| match name {
        "first" => first += 1,
        "second" => second += 1,
        "both-of-them" => {
            first += 1;
            second += 1;
        }
        "draw-again" => drawn += 1,
        "own" | "family" | "echo" | "leaving" | "arriving" | "events" | "a-menu" | "fields"
        | "things" | "nothing" => shown.set(name),
        "tall" => is_tall.toggle(),
        _ => {
            ask(name, &waits);
        }
    });
    rsx! {
        style { {STYLES} }
        div { id: "controls", style: "display: none;",
            for name in CONTROLS {
                button {
                    key: "{name}",
                    r#type: "button",
                    id: name,
                    onclick: move |_| control.call(name),
                }
            }
        }
        div { id: "stage", "data-drawn": "{drawn}",
            match shown() {
                "own" => rsx! {
                    Own { first: first(), second: second() }
                },
                "family" => rsx! {
                    Outer { count: first() }
                },
                "echo" => rsx! {
                    Echoing { count: first() }
                    Inner { count: first() }
                },
                "leaving" => rsx! {
                    Leaving {}
                },
                "arriving" => rsx! {
                    Arriving {}
                },
                "events" => rsx! {
                    Heard {}
                },
                "a-menu" => rsx! {
                    Menu {}
                },
                "fields" => rsx! {
                    Fields {}
                },
                "things" => rsx! {
                    div { id: "scroller",
                        div {
                            for item in 1..=5 {
                                p { key: "{item}", class: "item", id: "item-{item}", "{item}" }
                            }
                        }
                    }
                    div { id: "other",
                        div {}
                    }
                    div { id: "box", class: if is_tall() { "tall" } }
                    div { id: "spins" }
                },
                _ => rsx! {},
            }
        }
    }
}
