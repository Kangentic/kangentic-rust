use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_ui_utils_text::look::tooltip::tip_label;

use crate::Tooltip;
use crate::list_keys::use_value_keys;
use crate::page::{self, ElementRef, Frame, SizeWatch, use_element_ref};

#[derive(Debug, Clone, PartialEq, Default)]
pub struct SegmentedControlOption<Value> {
    pub value: Value,
    pub label: String,
    pub aria_label: Option<String>,
    pub icon: Option<Element>,
    pub trailing: Option<Element>,
    pub test_id: Option<String>,
    pub tip: Option<String>,
    pub disabled: bool,
    /// Its tooltip while it is disabled.
    pub disabled_reason: Option<String>,
}

impl<Value: Default> SegmentedControlOption<Value> {
    pub fn new(value: Value, label: impl Into<String>) -> Self {
        Self {
            value,
            label: label.into(),
            ..Self::default()
        }
    }
}

/// What the control stands on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SegmentedControlGround {
    #[default]
    Control,
    Raised,
}

/// Where the marking of the chosen option is.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Thumb {
    left: f64,
    width: f64,
    slide: bool,
}

struct Tone {
    track: &'static str,
    thumb: &'static str,
}

struct OptionText {
    padding: &'static str,
    tight_padding: &'static str,
    size: &'static str,
    selected: &'static str,
    idle: &'static str,
    idle_hover: &'static str,
    disabled: &'static str,
}

const fn tone_of(quiet: bool, ground: SegmentedControlGround) -> Tone {
    if !quiet && matches!(ground, SegmentedControlGround::Raised) {
        Tone {
            track: "bg-surface/50 border-edge/30",
            thumb: "bg-surface-raised shadow-sm",
        }
    } else {
        Tone {
            track: "bg-surface border-edge-input",
            thumb: "bg-surface-control",
        }
    }
}

const fn text_of(quiet: bool) -> OptionText {
    if quiet {
        OptionText {
            padding: "px-3",
            tight_padding: "px-1",
            size: "py-1.5 text-xs",
            selected: "text-fg-secondary",
            idle: "text-fg-muted",
            idle_hover: "hover:text-fg-secondary",
            disabled: "text-fg-disabled",
        }
    } else {
        OptionText {
            padding: "px-3",
            tight_padding: "px-1",
            size: "py-1 text-sm font-medium",
            selected: "text-fg",
            idle: "text-fg-muted",
            idle_hover: "hover:text-fg",
            disabled: "text-fg-disabled",
        }
    }
}

const STEPS: [&str; 4] = ["ArrowRight", "ArrowDown", "ArrowLeft", "ArrowUp"];

/// The option a key goes to. The outer `None` is a key that is not the control's, the inner one a key with
/// nowhere to go.
fn option_for_key(key: &str, active: usize, is_disabled: &[bool]) -> Option<Option<usize>> {
    let count = is_disabled.len();
    if let Some(step) = STEPS.iter().position(|step| *step == key) {
        let next = |hop: usize| {
            if step < 2 {
                (active + hop) % count
            } else {
                (active + count - hop) % count
            }
        };
        return Some((1..count).map(next).find(|index| !is_disabled[*index]));
    }
    match key {
        "Home" => Some((0..count).find(|index| !is_disabled[*index])),
        "End" => Some((0..count).rev().find(|index| !is_disabled[*index])),
        _ => None,
    }
}

/// What the marking remembers between measurements.
#[derive(Default)]
struct Measuring {
    watch: RefCell<Option<SizeWatch>>,
    retry: RefCell<Option<Frame>>,
    last_placed: Cell<Option<usize>>,
}

/// Puts the marking on the option. While something around the control grows or shrinks it is measured again
/// in each frame.
fn measure(
    row: &ElementRef,
    active: usize,
    measuring: &Rc<Measuring>,
    mut thumb: Signal<Option<Thumb>>,
) {
    let Some(row_element) = row.get() else {
        return;
    };
    let options = page::all_in(&row_element, ":scope > [role=\"radio\"]");
    let Some(option) = options.get(active) else {
        return;
    };
    let row_rect = row_element.get_bounding_client_rect();
    let option_rect = option.get_bounding_client_rect();
    let style =
        page::window().and_then(|window| window.get_computed_style(&row_element).ok().flatten());
    let width = style.and_then(|style| style.get_property_value("width").ok());
    let layout_width: f64 = width
        .and_then(|width| width.trim_end_matches("px").parse().ok())
        .unwrap_or_default();
    let is_transformed = layout_width > 0.0 && (row_rect.width() - layout_width).abs() > 0.05;
    let divisor = if is_transformed {
        row_rect.width() / layout_width
    } else {
        1.0
    };
    let last_placed = measuring.last_placed.replace(Some(active));
    let next = Thumb {
        left: (option_rect.left() - row_rect.left()) / divisor,
        width: option_rect.width() / divisor,
        slide: last_placed.is_some_and(|last| last != active),
    };
    let current = *thumb.peek();
    #[expect(
        clippy::float_cmp,
        reason = "the same measurement gives the same number"
    )]
    let is_same =
        current.is_some_and(|current| current.left == next.left && current.width == next.width);
    if !is_same {
        thumb.set(Some(next));
    }
    if is_transformed {
        let (row, again) = (row.clone(), Rc::downgrade(measuring));
        let retry = Frame::new(move || {
            if let Some(measuring) = again.upgrade() {
                measure(&row, active, &measuring, thumb);
            }
        });
        *measuring.retry.borrow_mut() = retry;
    }
}

/// A few choices in one track, of which one is marked. The arrow keys, Home and End move the choice.
#[component]
pub fn SegmentedControl<Value: Clone + PartialEq + 'static>(
    options: Vec<SegmentedControlOption<Value>>,
    value: Value,
    onchange: EventHandler<Value>,
    #[props(default)] ground: SegmentedControlGround,
    /// Smaller and paler, for a row of a settings card.
    #[props(default)]
    quiet: bool,
    #[props(default)] label_class: String,
    #[props(default)] tight: bool,
    option_spacing_class: Option<String>,
    #[props(default)] full_width: bool,
    test_id: Option<String>,
    aria_label: Option<String>,
    #[props(default)] class: String,
    #[props(default)] disabled: bool,
) -> Element {
    let track = use_element_ref();
    let row = use_element_ref();
    let thumb = use_signal(|| None::<Thumb>);
    let measuring = use_hook(|| Rc::new(Measuring::default()));
    let active = options
        .iter()
        .position(|option| option.value == value)
        .unwrap_or_default();

    // The same options in the same order keep their elements, and the watch hears when one of those changes its size.
    // To measure at each drawing made the browser lay out the whole page once more when a project opened.
    let shown: Vec<Value> = options.iter().map(|option| option.value.clone()).collect();
    use_effect({
        let (track, row) = (track.clone(), row.clone());
        use_reactive!(|active, shown| {
            let _ = shown;
            measuring.retry.borrow_mut().take();
            measure(&row, active, &measuring, thumb);
            let watch = SizeWatch::new({
                let (row, measuring) = (row.clone(), Rc::downgrade(&measuring));
                move || {
                    if let Some(measuring) = measuring.upgrade() {
                        measure(&row, active, &measuring, thumb);
                    }
                }
            });
            if let Some((watch, track)) = watch.as_ref().zip(track.get()) {
                watch.watch(&track);
                for option in page::all_in(&track, ":scope > div > [role=\"radio\"]") {
                    watch.watch(&option);
                }
            }
            *measuring.watch.borrow_mut() = watch;
        })
    });

    let keys = use_value_keys(options.iter().map(|option| &option.value));
    let is_disabled: Vec<bool> = options.iter().map(|option| option.disabled).collect();
    let values: Vec<Value> = options.iter().map(|option| option.value.clone()).collect();
    let keydown = {
        let row = row.clone();
        move |event: KeyboardEvent| {
            if disabled {
                return;
            }
            let Some(next) = option_for_key(&event.key().to_string(), active, &is_disabled) else {
                return;
            };
            event.prevent_default();
            page::stop(&event);
            let Some(next) = next.filter(|next| *next != active) else {
                return;
            };
            let buttons = row
                .get()
                .map(|row| page::all_in(&row, ":scope > [role=\"radio\"]"));
            if let Some(button) = buttons.and_then(|buttons| buttons.get(next).cloned()) {
                page::focus(&button);
            }
            onchange.call(values[next].clone());
        }
    };

    let tone = tone_of(quiet, ground);
    let text = text_of(quiet);
    let corners = if quiet { "rounded" } else { "rounded-md" };
    let width = if full_width { "flex w-full" } else { "" };
    let dimmed = if disabled { "opacity-50" } else { "" };
    let row_width = if full_width { "w-full" } else { "" };
    let spacing = option_spacing_class.unwrap_or_else(|| {
        format!(
            "{} gap-1.5",
            if tight {
                text.tight_padding
            } else {
                text.padding
            }
        )
    });
    rsx! {
        div {
            onmounted: move |event| track.keep(&event),
            role: "radiogroup",
            "aria-label": aria_label,
            onkeydown: keydown,
            "data-testid": test_id,
            "data-quiet": if quiet { "true" },
            class: "inline-flex {corners} border p-0.5 {tone.track} {width} {dimmed} {class}",
            div {
                onmounted: move |event| row.keep(&event),
                class: "relative flex items-stretch {row_width}",
                if let Some(thumb) = thumb() {
                    span {
                        "aria-hidden": "true",
                        class: if thumb.slide {
                            "kng-segmented-thumb absolute inset-y-0 left-0 rounded {tone.thumb} transition-[transform,width] duration-150 ease-out"
                        } else {
                            "kng-segmented-thumb absolute inset-y-0 left-0 rounded {tone.thumb} "
                        },
                        style: "transform:translateX({thumb.left}px);width:{thumb.width}px",
                    }
                }
                {
                    options.into_iter().zip(keys).enumerate().map(|(index, (option, key))| {
                        let is_selected = index == active;
                        let is_disabled = disabled || option.disabled;
                        let look = if is_selected {
                            text.selected.to_owned()
                        } else if option.disabled && !disabled {
                            text.disabled.to_owned()
                        } else {
                            format!("{} {}", text.idle, if disabled { "" } else { text.idle_hover })
                        };
                        let grow = if full_width { "flex-1" } else { "" };
                        let cursor = if is_disabled { "cursor-not-allowed" } else { "cursor-pointer" };
                        let size = text.size;
                        let class = format!("relative z-[1] flex items-center justify-center rounded {spacing} {size} whitespace-nowrap transition-colors focus:outline-none focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-accent {grow} {look} {cursor}");
                        let label = tip_label(is_disabled, option.disabled_reason.as_deref(), option.tip.as_deref()).to_owned();
                        let label_class = label_class.clone();
                        rsx! {
                            Tooltip {
                                key: "{key}",
                                label,
                                draw: move |tip: Vec<Attribute>| {
                                    let value = option.value.clone();
                                    rsx! {
                                        button {
                                            r#type: "button",
                                            role: "radio",
                                            "aria-checked": "{is_selected}",
                                            tabindex: if is_selected { "0" } else { "-1" },
                                            disabled: is_disabled,
                                            "aria-label": option.aria_label.as_ref().unwrap_or(&option.label).clone(),
                                            onclick: move |_| onchange.call(value.clone()),
                                            "data-testid": option.test_id.clone(),
                                            "data-selected": "{is_selected}",
                                            class: class.clone(),
                                            ..tip,
                                            {option.icon.clone()}
                                            span { class: label_class.clone(), {option.label.clone()} }
                                            {option.trailing.clone()}
                                        }
                                    }
                                },
                            }
                        }
                    })
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cases of `tests/ui/segmented-control.spec.ts`: the ends meet, and a disabled option is passed.
    #[test]
    fn a_key_goes_round_and_passes_what_is_disabled() {
        let open = [false, false, false];
        assert_eq!(option_for_key("ArrowRight", 2, &open), Some(Some(0)));
        assert_eq!(option_for_key("ArrowUp", 0, &open), Some(Some(2)));
        assert_eq!(option_for_key("Tab", 0, &open), None);
        let last_is_off = [false, false, true];
        assert_eq!(option_for_key("ArrowDown", 1, &last_is_off), Some(Some(0)));
        assert_eq!(option_for_key("ArrowLeft", 0, &last_is_off), Some(Some(1)));
        assert_eq!(option_for_key("End", 0, &last_is_off), Some(Some(1)));
        assert_eq!(option_for_key("Home", 1, &[true, false]), Some(Some(1)));
        assert_eq!(option_for_key("ArrowRight", 0, &[false, true]), Some(None));
        assert_eq!(option_for_key("ArrowRight", 0, &[false]), Some(None));
    }
}
