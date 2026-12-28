use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_content::board::label_palette::LABEL_PALETTE;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::page::{self, ElementRef, use_element_ref};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::PALETTE;

use crate::hex_color_picker::HexColorPicker;

/// The colors the picker offers.
pub const PRESET_COLORS: [&str; LABEL_PALETTE.len()] = {
    let mut colors = [""; LABEL_PALETTE.len()];
    let mut index = 0;
    while index < colors.len() {
        colors[index] = LABEL_PALETTE[index].hex;
        index += 1;
    }
    colors
};

const WIDTH: f64 = 200.0;
const HEIGHT: f64 = 300.0;
const WINDOW_MARGIN: f64 = 16.0;
const GAP: f64 = 4.0;

/// Whether it is `#` and six hex digits.
fn is_hex_color(text: &str) -> bool {
    let digits = text.strip_prefix('#');
    digits.is_some_and(|digits| {
        digits.len() == 6 && digits.bytes().all(|digit| digit.is_ascii_hexdigit())
    })
}

/// Under the trigger, or over it where the window ends.
fn place_at(trigger: &web_sys::Element) -> (f64, f64) {
    let trigger = trigger.get_bounding_client_rect();
    let (window_width, window_height) = page::window_size();
    let (mut top, mut left) = (trigger.bottom() + GAP, trigger.left());
    if left + WIDTH > window_width - WINDOW_MARGIN {
        left = window_width - WIDTH - WINDOW_MARGIN;
    }
    if top + HEIGHT > window_height - WINDOW_MARGIN {
        top = trigger.top() - HEIGHT - GAP;
    }
    (top, left)
}

/// Some colors to pick from, and a button for any other.
#[component]
pub fn ColorPickerPopover(
    #[props(into)] color: String,
    /// The button that opened it. A press on it does not close the picker.
    trigger: ElementRef,
    onchange: EventHandler<String>,
    onclose: EventHandler<()>,
    #[props(default = PRESET_COLORS.map(str::to_owned).to_vec())] preset_colors: Vec<String>,
) -> Element {
    let custom_color_label = t!("Custom color");
    let popover = use_element_ref();
    let mut show_custom_picker = use_signal(|| false);
    let mut hex_input = use_signal(|| color.clone());
    let mut position = use_signal(|| (0.0, 0.0));
    let is_custom_color = !preset_colors.contains(&color);

    use_effect({
        let trigger = trigger.clone();
        move || {
            if let Some(trigger) = trigger.get() {
                position.set(place_at(&trigger));
            }
        }
    });
    page::use_outside_press(true, [&popover, &trigger], move || onclose.call(()));
    page::use_escape(true, move |event| {
        event.stop_propagation();
        onclose.call(());
    });

    let presets = preset_colors.into_iter().map(|preset| {
        let look = if color == preset {
            "border-white/60 scale-110"
        } else {
            "border-transparent hover:border-fg-faint"
        };
        let picked = preset.clone();
        rsx! {
            button {
                key: "{preset}",
                r#type: "button",
                onclick: move |_| {
                    onchange.call(picked.clone());
                    hex_input.set(picked.clone());
                    show_custom_picker.set(false);
                    onclose.call(());
                },
                class: "w-6 h-6 rounded-full border-2 transition-all {look}",
                background_color: preset,
            }
        }
    });
    let custom_look = if is_custom_color {
        "border-white/60 scale-110"
    } else if show_custom_picker() {
        "border-white/60 bg-surface-hover"
    } else {
        "border-edge-input hover:border-fg-muted bg-surface-raised"
    };
    let custom_color = is_custom_color.then(|| color.clone());
    let (top, left) = position();
    let given = color.clone();
    rsx! {
        div {
            onmounted: move |event| popover.keep(&event),
            "data-dismissable-layer": "true",
            class: "fixed z-[60] bg-surface-raised border border-edge rounded-lg shadow-xl p-2",
            top: "{top}px",
            left: "{left}px",
            onclick: move |event| page::stop(&event),
            div { class: "grid grid-cols-6 gap-1.5 place-items-center",
                {presets}
                Tooltip {
                    label: custom_color_label.clone(),
                    draw: move |tip: Vec<Attribute>| rsx! {
                        button {
                            r#type: "button",
                            onclick: move |_| show_custom_picker.toggle(),
                            class: "w-6 h-6 rounded-full border-2 flex items-center justify-center transition-all {custom_look}",
                            background_color: custom_color.clone(),
                            "aria-label": custom_color_label.clone(),
                            ..tip,
                            Icon {
                                icon: PALETTE,
                                size: 10.0,
                                class: if is_custom_color { "text-white" } else { "text-fg-muted" },
                            }
                        }
                    },
                }
            }
            if show_custom_picker() {
                div { class: "mt-3 space-y-2",
                    HexColorPicker {
                        color,
                        onchange: move |new_color: String| {
                            onchange.call(new_color.clone());
                            hex_input.set(new_color);
                        },
                        class: "!w-full",
                    }
                    input {
                        r#type: "text",
                        value: hex_input(),
                        oninput: move |event| {
                            let value = event.value();
                            hex_input.set(value.clone());
                            if is_hex_color(&value) {
                                onchange.call(value.to_lowercase());
                            }
                        },
                        onfocusout: move |_| {
                            if !is_hex_color(&hex_input.peek()) {
                                hex_input.set(given.clone());
                            }
                        },
                        class: "w-full bg-surface-control border border-edge-input rounded px-3 py-1.5 text-sm text-fg font-mono focus:outline-none focus:border-accent",
                        placeholder: "#000000",
                        maxlength: "7",
                    }
                }
            }
        }
    }
}
