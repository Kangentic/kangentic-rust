//! The field that floats under the picked lines: `LineCommentField.tsx`.

use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::future::LocalBoxFuture;
use kangentic_i18n::t;
use kangentic_ui_common::page::{self, ElementRef, use_document_capture, use_element_ref};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{ARROW_UP, LOADER_CIRCLE};
use kangentic_ui_stores_board::screen::{EndOfLife, Life, use_effect_on};
use wasm_bindgen::JsCast;
use web_sys::HtmlTextAreaElement;

use crate::app::use_changes_app;

/// About five lines of text. After that it scrolls.
const MAX_TEXT_HEIGHT: i32 = 110;
/// Text that is higher has wrapped.
const ONE_ROW_HEIGHT: i32 = 20;

/// Makes the field as high as its text, up to the most it may be, and gives the height of the text: `fitTextarea`.
pub fn fit_textarea(area: &HtmlTextAreaElement) -> i32 {
    let style = area.style();
    // None of these fails: a browser knows them all.
    let set = |name: &str, value: &str| drop(style.set_property(name, value));
    // A bar that comes and goes would change where the text wraps.
    set("overflow-y", "hidden");
    set("height", "auto");
    let height = area.scroll_height();
    set("height", &format!("{}px", height.min(MAX_TEXT_HEIGHT)));
    set(
        "overflow-y",
        if height > MAX_TEXT_HEIGHT {
            "auto"
        } else {
            "hidden"
        },
    );
    height
}

fn text_area(area: &ElementRef) -> Option<HtmlTextAreaElement> {
    area.get()?.dyn_into().ok()
}

/// Whether the component is still there.
pub(crate) fn use_life() -> Life {
    let (life, _) = use_hook(|| {
        let life = Life::default();
        let end: Rc<EndOfLife> = Rc::new(life.clone().end_on_drop());
        (life, end)
    });
    life
}

/// One row has round ends and its button beside the text. Text that wraps puts the button under it, until the field is
/// empty again. `onsend` answers whether the text went, and the field keeps one that did not.
#[component]
pub fn LineCommentField(
    /// Where it floats over the diff.
    style: String,
    onsend: Callback<String, LocalBoxFuture<'static, bool>>,
    onclose: Callback<()>,
    /// Another number has it take the keyboard again.
    focus_token: u32,
) -> Element {
    let app = use_changes_app();
    let life = use_life();
    let mut text = use_signal(String::new);
    let mut stacked = use_signal(|| false);
    let mut sending = use_signal(|| false);
    let root = use_element_ref();
    let area = use_element_ref();

    let fitted = area.clone();
    use_effect_on((text(), stacked()), move |_| {
        if let Some(area) = text_area(&fitted) {
            fit_textarea(&area);
        }
    });
    let focused = area.clone();
    use_effect_on(focus_token, move |_| {
        if let Some(area) = focused.get() {
            page::focus(&area);
        }
    });
    let around = root.clone();
    use_document_capture(true, "mousedown", move |event| {
        if !around.contains(page::target_node(&event).as_ref()) && text.peek().trim().is_empty() {
            onclose.call(());
        }
    });

    let changed = area.clone();
    let change = move |event: FormEvent| {
        let value = event.value();
        let is_empty = value.is_empty();
        text.set(value);
        if is_empty {
            stacked.set(false);
        } else if !stacked()
            && text_area(&changed).is_some_and(|area| fit_textarea(&area) > ONE_ROW_HEIGHT + 4)
        {
            stacked.set(true);
        }
    };
    let send = use_callback(move |()| {
        let message = text.peek().trim().to_owned();
        if message.is_empty() || *sending.peek() {
            return;
        }
        sending.set(true);
        let life = life.clone();
        // It goes on when the field closes meanwhile.
        drop(app.start(async move {
            let went = onsend.call(message).await;
            if life.is_over() {
                return;
            }
            sending.set(false);
            if went {
                text.set(String::new());
                stacked.set(false);
            }
        }));
    });
    let press = move |event: KeyboardEvent| {
        if event.is_composing() {
            return;
        }
        if event.key() == Key::Enter && !event.modifiers().shift() {
            event.prevent_default();
            send.call(());
        } else if event.key() == Key::Escape {
            // It closes the field and not the window around it.
            event.prevent_default();
            page::stop(&event);
            onclose.call(());
        }
    };

    let can_send = !text.read().trim().is_empty() && !sending();
    let is_stacked = stacked();
    let layout = if is_stacked {
        "flex-col items-stretch gap-0.5 rounded-xl pt-2 pb-[5px] pl-3.5 pr-3.5"
    } else {
        "items-end gap-1.5 rounded-[19px] py-[5px] pl-3.5 pr-[5px]"
    };
    let width = if is_stacked { "w-full" } else { "flex-1" };
    let place = if is_stacked { "-mr-[9px] self-end" } else { "" };
    let fill = if can_send {
        "bg-accent-emphasis text-accent-on hover:bg-accent"
    } else {
        "bg-surface-hover text-fg-faint"
    };
    rsx! {
        div {
            onmounted: move |event| root.keep(&event),
            style,
            "data-testid": "line-comment-field",
            "data-stacked": "{is_stacked}",
            "data-dismissable-layer": "true",
            class: "absolute z-20 flex border border-edge-input bg-surface-raised shadow-lg transition-[border-radius] duration-100 {layout}",
            textarea {
                onmounted: move |event| area.keep_text_area(&event),
                rows: "1",
                value: text,
                oninput: change,
                onkeydown: press,
                placeholder: t!("Message the agent"),
                "aria-label": t!("Message the agent about the picked lines"),
                "data-testid": "line-comment-input",
                class: "{width} min-w-0 resize-none bg-transparent py-[3px] text-xs leading-5 text-fg placeholder:text-fg-faint outline-none",
            }
            button {
                r#type: "button",
                onclick: move |_| send.call(()),
                disabled: !can_send,
                "aria-label": t!("Send to the agent"),
                "data-testid": "line-comment-send",
                class: "flex h-7 w-7 flex-shrink-0 items-center justify-center rounded-full transition-colors {place} {fill}",
                if sending() {
                    Icon { icon: LOADER_CIRCLE, size: 14.0, class: "animate-spin" }
                } else {
                    Icon { icon: ARROW_UP, size: 15.0 }
                }
            }
        }
    }
}
