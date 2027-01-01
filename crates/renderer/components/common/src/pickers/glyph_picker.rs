use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CHECK, CHEVRON_DOWN};

use crate::overlays::overlay_popover::OverlayPopover;
use crate::overlays::popover_position::{PopoverOptions, use_popover_position};
use crate::page::{self, ElementRef, use_element_ref};

#[derive(Debug, Clone, PartialEq)]
pub struct GlyphPickerChoice {
    pub value: String,
    pub label: String,
    pub glyph: Element,
    /// A line under it.
    pub divider_after: bool,
}

const OPTION: &str = "[role=\"option\"]";

fn focus_selected_option(menu: &ElementRef) {
    let Some(menu) = menu.get() else {
        return;
    };
    let options = page::all_in(&menu, OPTION);
    let is_selected = |option: &&web_sys::Element| {
        option.get_attribute("aria-selected").as_deref() == Some("true")
    };
    if let Some(option) = options.iter().find(is_selected).or_else(|| options.first()) {
        page::focus(option);
    }
}

fn focus_trigger(trigger: &ElementRef) {
    if let Some(trigger) = trigger.get() {
        page::focus(&trigger);
    }
}

/// A select whose choices have a glyph before their name.
#[component]
pub fn GlyphPicker(
    value: String,
    choices: Vec<GlyphPickerChoice>,
    onchange: EventHandler<String>,
    #[props(into)] test_id: String,
    #[props(into)] aria_label: String,
    /// How wide the place of a glyph is.
    glyph_slot_width: f64,
) -> Element {
    let mut open = use_signal(|| false);
    let trigger = use_element_ref();
    let menu = use_element_ref();
    // An arrow key opened the menu, so the focus goes in.
    let focuses_option = use_hook(|| Rc::new(Cell::new(false)));
    let placement = use_popover_position(&trigger, &menu, open(), PopoverOptions::UNDER_FIELD);
    page::use_outside_press(open(), [&menu, &trigger], move || open.set(false));
    page::use_escape(open(), {
        let trigger = trigger.clone();
        move |event| {
            event.prevent_default();
            event.stop_propagation();
            open.set(false);
            focus_trigger(&trigger);
        }
    });
    use_effect({
        let (menu, focuses_option) = (menu.clone(), Rc::clone(&focuses_option));
        move || {
            if open() && focuses_option.replace(false) {
                focus_selected_option(&menu);
            }
        }
    });
    let selected = choices
        .iter()
        .find(|choice| choice.value == value)
        .or_else(|| choices.first())
        .cloned();
    let keydown = {
        let menu = menu.clone();
        move |event: KeyboardEvent| {
            if event.key() != Key::ArrowDown {
                return;
            }
            event.prevent_default();
            if open() {
                focus_selected_option(&menu);
                return;
            }
            focuses_option.set(true);
            open.set(true);
        }
    };
    let kept = trigger.clone();
    let (value_shown, name) = (value.clone(), aria_label.clone());
    let (glyph, label) = selected.map(|choice| (choice.glyph, choice.label)).unzip();
    rsx! {
        div { class: "relative",
            button {
                onmounted: move |event| kept.keep(&event),
                r#type: "button",
                "data-testid": test_id.clone(),
                "aria-label": name,
                "aria-haspopup": "listbox",
                "aria-expanded": "{open}",
                "data-value": value_shown,
                onclick: move |_| open.toggle(),
                onkeydown: keydown,
                class: "flex w-full cursor-pointer items-center gap-2 rounded border border-edge-input bg-surface-control px-3 py-1.5 text-left text-sm text-fg-tertiary focus:border-accent focus:outline-none",
                {glyph}
                span { class: "min-w-0 flex-1 truncate", {label} }
                Icon { icon: CHEVRON_DOWN, size: 14.0, class: "shrink-0 text-fg-muted" }
            }
            // It is gone at once when it closes, with no way out.
            if open() {
                OverlayPopover {
                    open: true,
                    popover: menu.clone(),
                    portal: true,
                    transform_origin: placement.center_origin(),
                    class: "fixed z-[2147483646] max-h-72 overflow-y-auto rounded-lg border border-edge bg-surface-raised py-1 shadow-xl",
                    "data-testid": "{test_id}-menu",
                    div { role: "listbox", "aria-label": aria_label,
                        for (index , choice) in choices.into_iter().enumerate() {
                            GlyphOption {
                                key: "{index}:{choice.value}",
                                is_selected: choice.value == value,
                                choice,
                                onpick: {
                                    let trigger = trigger.clone();
                                    move |value| {
                                        onchange.call(value);
                                        open.set(false);
                                        focus_trigger(&trigger);
                                    }
                                },
                                onleave: {
                                    let trigger = trigger.clone();
                                    move |()| {
                                        open.set(false);
                                        focus_trigger(&trigger);
                                    }
                                },
                                menu: menu.clone(),
                                trigger: trigger.clone(),
                                test_id: test_id.clone(),
                                glyph_slot_width,
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn GlyphOption(
    choice: GlyphPickerChoice,
    is_selected: bool,
    onpick: EventHandler<String>,
    /// Tab leaves the menu.
    onleave: EventHandler<()>,
    menu: ElementRef,
    trigger: ElementRef,
    test_id: String,
    glyph_slot_width: f64,
) -> Element {
    let own = use_element_ref();
    let value = choice.value.clone();
    let keydown = {
        let own = own.clone();
        move |event: KeyboardEvent| {
            let is_down = event.key() == Key::ArrowDown;
            if is_down || event.key() == Key::ArrowUp {
                event.prevent_default();
                let options = menu
                    .get()
                    .map(|menu| page::all_in(&menu, OPTION))
                    .unwrap_or_default();
                let own = own.get();
                let place = options
                    .iter()
                    .position(|option| Some(option) == own.as_ref());
                let next = place.and_then(|place| {
                    if is_down {
                        Some(place + 1)
                    } else {
                        place.checked_sub(1)
                    }
                });
                match next.and_then(|next| options.get(next)) {
                    Some(next) => page::focus(next),
                    None if !is_down => focus_trigger(&trigger),
                    None => {}
                }
            } else if event.key() == Key::Tab {
                event.prevent_default();
                onleave.call(());
            }
        }
    };
    rsx! {
        div {
            button {
                onmounted: move |event| own.keep(&event),
                r#type: "button",
                role: "option",
                "aria-selected": "{is_selected}",
                "data-testid": "{test_id}-option",
                "data-value": choice.value,
                onclick: move |_| onpick.call(value.clone()),
                onkeydown: keydown,
                class: "flex w-full cursor-pointer items-center gap-2 px-3 py-1.5 text-left text-sm hover:bg-surface-hover",
                span {
                    class: "flex shrink-0 justify-center",
                    style: "width:{glyph_slot_width}px",
                    "aria-hidden": "true",
                    {choice.glyph}
                }
                span { class: "min-w-0 flex-1 truncate text-fg", {choice.label} }
                if is_selected {
                    Icon { icon: CHECK, size: 14.0, class: "shrink-0 text-accent" }
                }
            }
            if choice.divider_after {
                div { "data-testid": "{test_id}-divider", class: "my-1 h-px bg-edge", "aria-hidden": "true" }
            }
        }
    }
}
