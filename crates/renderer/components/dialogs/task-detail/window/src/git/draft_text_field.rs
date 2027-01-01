//! A text an agent can draft: `DraftTextField.tsx`.

use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::fields::field::FIELD_CONTROL_CLASS;
use kangentic_ui_common::page::{ElementRef, use_element_ref};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::SPARKLE;
use kangentic_ui_stores_board::screen::use_effect_on;
use wasm_bindgen::JsCast;
use web_sys::HtmlElement;

const MIN_ROWS: i32 = 6;
const MAX_ROWS: i32 = 14;
const LINE_PX: i32 = 20;
/// The padding and the border.
const CHROME_PX: i32 = 18;

/// The height of a field whose text needs `scroll_height`.
#[must_use]
pub fn field_height(scroll_height: i32) -> i32 {
    (scroll_height + 2).clamp(
        MIN_ROWS * LINE_PX + CHROME_PX,
        MAX_ROWS * LINE_PX + CHROME_PX,
    )
}

/// Makes the field as high as its text, until the person drags it to a height of their own.
fn use_own_height(field: &ElementRef, value: &str) {
    let own_height = use_hook(|| Rc::new(Cell::new(None::<i32>)));
    let sized_by_user = use_hook(|| Rc::new(Cell::new(false)));
    let field = field.clone();
    use_effect_on(value.to_owned(), move |_| {
        let field = field
            .get()
            .and_then(|field| field.dyn_into::<HtmlElement>().ok());
        let Some(field) = field.filter(|_| !sized_by_user.get()) else {
            return;
        };
        if own_height
            .get()
            .is_some_and(|height| (field.offset_height() - height).abs() > 2)
        {
            sized_by_user.set(true);
            return;
        }
        let style = field.style();
        // Neither fails: both are heights a browser knows.
        let _ = style.set_property("height", "auto");
        let height = field_height(field.scroll_height());
        let _ = style.set_property("height", &format!("{height}px"));
        own_height.set(Some(field.offset_height()));
    });
}

/// Without `ondraft` there is nobody to write one.
#[component]
pub fn DraftTextField(
    label: String,
    value: String,
    onchange: EventHandler<String>,
    placeholder: Option<String>,
    drafting: bool,
    drafting_label: String,
    ondraft: Option<EventHandler<()>>,
    draft_tip: String,
    #[props(default)] disabled: bool,
    test_id: String,
) -> Element {
    let field = use_element_ref();
    use_own_height(&field, &value);
    let room = if ondraft.is_some() { "pr-10" } else { "" };
    let dimmed = if drafting { "opacity-60" } else { "" };
    let draft_test_id = format!("{test_id}-draft");
    let drafting_test_id = format!("{test_id}-drafting");
    rsx! {
        label { class: "block",
            span { class: "mb-1 block text-xs font-medium text-fg-muted", {label} }
            span { class: "relative block",
                textarea {
                    onmounted: move |event| field.keep_text_area(&event),
                    value,
                    oninput: move |event| onchange.call(event.value()),
                    placeholder,
                    // As React writes it: Dioxus writes `readonly` as "true".
                    "readOnly": drafting.then_some(""),
                    disabled,
                    rows: i64::from(MIN_ROWS),
                    spellcheck: "true",
                    "data-initial-focus": "true",
                    "data-testid": test_id,
                    class: "{FIELD_CONTROL_CLASS} block min-h-[138px] resize-y leading-5 {room} {dimmed} disabled:opacity-60",
                }
                if let Some(ondraft) = ondraft {
                    Tooltip {
                        label: draft_tip.clone(),
                        draw: move |tip: Vec<Attribute>| rsx! {
                            button {
                                r#type: "button",
                                onclick: move |event| {
                                    event.prevent_default();
                                    ondraft.call(());
                                },
                                disabled: drafting || disabled,
                                "aria-label": draft_tip.clone(),
                                "data-testid": draft_test_id.clone(),
                                class: "absolute right-2 top-2 inline-flex size-6 items-center justify-center rounded border border-edge bg-surface-hover text-fg-secondary transition-colors hover:border-edge-input hover:text-fg disabled:cursor-default disabled:opacity-50",
                                ..tip,
                                Icon { icon: SPARKLE, size: 13.0 }
                            }
                        },
                    }
                }
                if drafting {
                    span {
                        class: "pointer-events-none absolute inset-0 flex select-none items-center justify-center gap-2 text-xs text-fg-secondary",
                        role: "status",
                        "data-testid": drafting_test_id,
                        span { "aria-hidden": "true", class: "kng-twinkle flex",
                            Icon { icon: SPARKLE, size: 14.0 }
                        }
                        {drafting_label}
                    }
                }
            }
        }
    }
}
