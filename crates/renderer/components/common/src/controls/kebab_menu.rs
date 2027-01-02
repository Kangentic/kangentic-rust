use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CHECK, ELLIPSIS};
use kangentic_ui_utils_text::look::tooltip::tip_label;
use wasm_bindgen::JsCast;
use web_sys::HtmlElement;

use crate::Tooltip;
use crate::overlays::menu_flyout::use_press_outside_menu;
use crate::overlays::overlay_popover::OverlayPopover;
use crate::overlays::popover_position::{PopoverOptions, use_popover_position};
use crate::overlays::portal::Draw;
use crate::page::{self, ElementRef, SizeWatch, use_element_ref};

const MENU_EDGE_GAP_PX: f64 = 8.0;

const DEFAULT_TRIGGER_CLASS: &str =
    "p-1.5 text-fg-faint hover:text-fg-tertiary hover:bg-surface-hover rounded transition-colors";

/// Moves a menu up as far as it stands out of the window, but not over the window's top.
fn keep_in_window(popover: &HtmlElement) {
    let style = popover.style();
    // A margin is refused only when it is no text the browser knows.
    let _ = style.set_property("margin-top", "");
    let top = f64::from(popover.offset_top());
    let overflow =
        top + f64::from(popover.offset_height()) - (page::window_size().1 - MENU_EDGE_GAP_PX);
    if overflow > 0.0 {
        let margin = overflow.min((top - MENU_EDGE_GAP_PX).max(0.0));
        let _ = style.set_property("margin-top", &format!("-{margin}px"));
    }
}

/// Keeps the open menu in the window while it changes size.
fn use_keep_in_window(popover: &ElementRef, open: bool) {
    let watch = use_hook(|| Rc::new(RefCell::new(None::<SizeWatch>)));
    let popover = popover.clone();
    use_effect(use_reactive!(|open| {
        watch.borrow_mut().take();
        let element = popover
            .get()
            .filter(|_| open)
            .and_then(|element| element.dyn_into::<HtmlElement>().ok());
        let Some(element) = element else {
            return;
        };
        keep_in_window(&element);
        let watched = element.clone();
        let size = SizeWatch::new(move || keep_in_window(&watched));
        if let Some(size) = &size {
            size.watch(&element);
        }
        *watch.borrow_mut() = size;
    }));
}

/// The menu behind three dots, or behind another icon. `draw` draws its items, and is given what closes it.
#[component]
pub fn KebabMenu(
    icon: Option<Element>,
    /// What it says in its tooltip, and its name. `Actions` without one.
    label: Option<String>,
    trigger_class: Option<String>,
    trigger_test_id: Option<String>,
    menu_test_id: Option<String>,
    /// The trigger shows its label itself.
    #[props(default)]
    label_shown: bool,
    #[props(into)] draw: Draw<Callback<()>>,
) -> Element {
    let label = label.unwrap_or_else(|| t!("Actions"));
    let mut open = use_signal(|| false);
    let container = use_element_ref();
    let popover = use_element_ref();
    use_popover_position(&container, &popover, open(), PopoverOptions::FIXED);
    use_keep_in_window(&popover, open());
    use_press_outside_menu(open(), [&container, &popover], move || open.set(false));
    page::use_escape(open(), move |event| {
        event.prevent_default();
        event.stop_immediate_propagation();
        open.set(false);
    });
    let close = use_callback(move |()| open.set(false));
    let is_open = open();
    let trigger_class = trigger_class.unwrap_or_else(|| DEFAULT_TRIGGER_CLASS.to_owned());
    rsx! {
        div {
            class: "relative flex-shrink-0",
            onmounted: move |event| container.keep(&event),
            Tooltip {
                label: if label_shown { String::new() } else { label.clone() },
                enabled: !is_open,
                draw: move |tip: Vec<Attribute>| rsx! {
                    button {
                        onclick: move |_| open.toggle(),
                        class: trigger_class.clone(),
                        "aria-label": (!label_shown).then(|| label.clone()),
                        "aria-expanded": "{is_open}",
                        "data-testid": trigger_test_id.clone(),
                        ..tip,
                        if let Some(icon) = icon.clone() {
                            {icon}
                        } else {
                            Icon { icon: ELLIPSIS, size: 16.0 }
                        }
                    }
                },
            }
            OverlayPopover {
                open: is_open,
                popover,
                portal: true,
                role: "menu",
                class: "fixed min-w-[170px] bg-surface-raised border border-edge-input rounded-md shadow-xl z-[2147483646] py-1",
                "data-testid": menu_test_id,
                {draw.with(close)}
            }
        }
    }
}

const ITEM_CLASS: &str = "w-full text-left px-3 py-1.5 [@media(max-height:720px)]:py-1 text-xs transition-colors flex items-center gap-2 text-fg-tertiary hover:bg-surface-hover hover:text-fg";
const DESTRUCTIVE_CLASS: &str = "w-full text-left px-3 py-1.5 [@media(max-height:720px)]:py-1 text-xs transition-colors flex items-center gap-2 text-red-400 hover:bg-red-400/10 hover:text-red-300";

#[component]
pub fn KebabMenuItem(
    icon: Element,
    #[props(into)] label: String,
    onclick: EventHandler<MouseEvent>,
    #[props(default)] destructive: bool,
    #[props(default)] disabled: bool,
    /// Its tooltip while it is disabled.
    disabled_reason: Option<String>,
    tip: Option<String>,
    test_id: Option<String>,
) -> Element {
    let look = if destructive {
        DESTRUCTIVE_CLASS
    } else {
        ITEM_CLASS
    };
    let dimmed = if disabled { " opacity-50" } else { "" };
    let class = format!("{look}{dimmed}");
    let text = tip_label(disabled, disabled_reason.as_deref(), tip.as_deref()).to_owned();
    rsx! {
        Tooltip {
            label: text,
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    onclick: move |event| onclick.call(event),
                    disabled,
                    class: class.clone(),
                    "data-testid": test_id.clone(),
                    ..tip,
                    {icon.clone()}
                    {label.clone()}
                }
            },
        }
    }
}

#[component]
pub fn KebabMenuDivider() -> Element {
    rsx! {
        div { class: "my-1 mx-2 border-t border-edge-input/50" }
    }
}

/// An item that is on or off.
#[component]
pub fn KebabMenuCheckItem(
    #[props(into)] label: String,
    checked: bool,
    onchange: EventHandler<()>,
    #[props(default)] disabled: bool,
    disabled_reason: Option<String>,
    test_id: Option<String>,
) -> Element {
    let dimmed = if disabled {
        " opacity-50 cursor-default hover:bg-transparent hover:text-fg-tertiary"
    } else {
        ""
    };
    let class = format!("{ITEM_CLASS}{dimmed}");
    let text = tip_label(disabled, disabled_reason.as_deref(), None).to_owned();
    rsx! {
        Tooltip {
            label: text,
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    role: "menuitemcheckbox",
                    "aria-checked": "{checked}",
                    onclick: move |_| onchange.call(()),
                    disabled,
                    class: class.clone(),
                    "data-testid": test_id.clone(),
                    ..tip,
                    span { class: "flex w-3.5 flex-shrink-0 items-center justify-center",
                        if checked {
                            Icon { icon: CHECK, size: 12.0, class: "text-accent" }
                        }
                    }
                    {label.clone()}
                }
            },
        }
    }
}
