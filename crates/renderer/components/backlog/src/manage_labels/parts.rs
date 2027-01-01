//! What the labels and the priorities have in common, which the original writes twice.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_shared_types::{AppConfigBacklog, ConfigPatch};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::badges::pill::{Pill, PillSize, TINTED_PILL_EDGE, TINTED_PILL_FILL};
use kangentic_ui_common::page::{self, ElementRef, use_element_ref};
use kangentic_ui_common::pickers::toolbar_search_filter::ToolbarControlCollapse;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{PENCIL, TRASH_2};
use kangentic_ui_stores_board::screen::use_effect_on;
use serde_json::{Map, json};

use super::color_picker_popover::ColorPickerPopover;

/// The color of a label that was given none, and of a new priority.
pub const GRAY: &str = "#6b7280";

/// The settings with the whole backlog part, as the original sends it for each change.
pub fn backlog_patch(backlog: &AppConfigBacklog) -> ConfigPatch {
    ConfigPatch(Map::from_iter([("backlog".to_owned(), json!(backlog))]))
}

pub fn skip_delete_confirm_patch() -> ConfigPatch {
    ConfigPatch(Map::from_iter([(
        "skipDeleteConfirm".to_owned(),
        json!(true),
    )]))
}

/// The toolbar button that opens a menu.
#[component]
pub fn MenuButton(
    open: Signal<bool>,
    button: ElementRef,
    label: String,
    label_hidden: bool,
    collapse: Option<ToolbarControlCollapse>,
    test_id: &'static str,
    icon: Element,
) -> Element {
    let is_open = open();
    let padding = collapse.map_or("px-3", |collapse| collapse.button);
    let look = if is_open {
        "text-fg border-accent/50 bg-surface-control/40"
    } else {
        "text-fg-muted hover:text-fg border-edge/50 hover:bg-surface-hover/40"
    };
    rsx! {
        Tooltip {
            label: if label_hidden { label.clone() } else { String::new() },
            enabled: !is_open,
            draw: move |tip: Vec<Attribute>| {
                let button = button.clone();
                rsx! {
                    button {
                        onmounted: move |event| button.keep(&event),
                        r#type: "button",
                        onclick: move |_| open.toggle(),
                        "aria-label": label.clone(),
                        class: "flex items-center gap-1.5 py-1.5 text-sm border rounded transition-colors {padding} {look}",
                        "data-testid": test_id,
                        ..tip,
                        {icon.clone()}
                        span { class: collapse.map(|collapse| collapse.label), {label.clone()} }
                    }
                }
            },
        }
    }
}

/// Closes a menu for a press outside of it, and for Escape, which goes no further.
pub fn use_ways_out(mut open: Signal<bool>, button: &ElementRef, popover: &ElementRef) {
    let is_open = open();
    page::use_outside_press(is_open, [popover, button], move || open.set(false));
    page::use_escape(is_open, move |event| {
        event.stop_propagation();
        open.set(false);
    });
}

/// Gives a field the keyboard once it is drawn. The original waits for a timer of no time.
#[derive(Clone, Copy, PartialEq)]
pub struct FocusLater(Signal<u32>);

pub fn use_focus_later(field: &ElementRef) -> FocusLater {
    let asked = use_signal(|| 0);
    let field = field.clone();
    use_effect_on(asked(), move |&asked| {
        if let Some(field) = field.get().filter(|_| asked > 0) {
            page::focus(&field);
        }
    });
    FocusLater(asked)
}

impl FocusLater {
    pub fn ask(mut self) {
        self.0 += 1;
    }
}

/// The new name of a row, while it is typed.
#[derive(Clone, PartialEq)]
pub struct Renaming {
    editing: Signal<bool>,
    value: Signal<String>,
    field: ElementRef,
    focus: FocusLater,
    /// Hears another name than the row has.
    onrename: EventHandler<String>,
}

pub fn use_renaming(onrename: EventHandler<String>) -> Renaming {
    let field = use_element_ref();
    let focus = use_focus_later(&field);
    Renaming {
        editing: use_signal(|| false),
        value: use_signal(String::new),
        field,
        focus,
        onrename,
    }
}

impl Renaming {
    pub fn is_editing(&self) -> bool {
        (self.editing)()
    }

    fn start(&self, name: &str) {
        let (mut value, mut editing) = (self.value, self.editing);
        value.set(name.to_owned());
        editing.set(true);
        self.focus.ask();
    }

    fn stop(&self) {
        let mut editing = self.editing;
        editing.set(false);
    }

    fn save(&self, name: &str) {
        // The browser takes the focus from a field that goes away, and React tells nobody of that.
        if !*self.editing.peek() {
            return;
        }
        let trimmed = js::trim(&self.value.peek()).to_owned();
        if !trimmed.is_empty() && trimmed != name {
            self.onrename.call(trimmed);
        }
        self.stop();
    }
}

/// The field over a row's name, or the room it would take.
#[component]
pub fn NameField(renaming: Renaming, name: String) -> Element {
    if !renaming.is_editing() {
        return rsx! {
            div { class: "flex-1" }
        };
    }
    let mut value = renaming.value;
    let (field, left, pressed) = (renaming.field.clone(), renaming.clone(), renaming);
    rsx! {
        div { class: "flex-1 min-w-0 flex items-center",
            input {
                onmounted: move |event| field.keep(&event),
                r#type: "text",
                value: value(),
                oninput: move |event| value.set(event.value()),
                onfocusout: {
                    let name = name.clone();
                    move |_| left.save(&name)
                },
                onkeydown: move |event: KeyboardEvent| match event.key() {
                    Key::Enter => pressed.save(&name),
                    Key::Escape => pressed.stop(),
                    _ => {}
                },
                class: "bg-surface-control border border-edge-input rounded px-2 py-0.5 text-sm text-fg focus:outline-none focus:border-accent w-full",
            }
        }
    }
}

#[component]
pub fn RenameButton(renaming: Renaming, name: String) -> Element {
    let label = t!("Rename", context: "button");
    rsx! {
        Tooltip {
            label: label.clone(),
            draw: move |tip: Vec<Attribute>| {
                let (renaming, name) = (renaming.clone(), name.clone());
                rsx! {
                    button {
                        r#type: "button",
                        onclick: move |_| renaming.start(&name),
                        class: "p-1 text-fg-disabled hover:text-fg-muted rounded transition-colors flex-shrink-0",
                        "aria-label": label.clone(),
                        ..tip,
                        Icon { icon: PENCIL, size: 12.0 }
                    }
                }
            },
        }
    }
}

#[component]
pub fn DeleteButton(label: String, ondelete: EventHandler<()>) -> Element {
    rsx! {
        Tooltip {
            label: label.clone(),
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    onclick: move |_| ondelete.call(()),
                    class: "p-1 text-fg-disabled hover:text-red-400 rounded transition-colors flex-shrink-0",
                    "aria-label": label.clone(),
                    ..tip,
                    Icon { icon: TRASH_2, size: 13.0 }
                }
            },
        }
    }
}

/// The colored part of a row, which opens the colors.
#[component]
pub fn ColorButton(color: String, onchange: EventHandler<String>, children: Element) -> Element {
    let label = t!("Change color");
    let mut show_color_picker = use_signal(|| false);
    let button = use_element_ref();
    let trigger = button.clone();
    rsx! {
        div { class: "relative flex-shrink-0",
            Tooltip {
                label: label.clone(),
                enabled: !show_color_picker(),
                draw: move |tip: Vec<Attribute>| {
                    let button = button.clone();
                    rsx! {
                        button {
                            onmounted: move |event| button.keep(&event),
                            r#type: "button",
                            onclick: move |_| show_color_picker.toggle(),
                            "aria-label": label.clone(),
                            ..tip,
                            {children.clone()}
                        }
                    }
                },
            }
            if show_color_picker() {
                ColorPickerPopover {
                    color,
                    trigger,
                    onchange,
                    onclose: move |()| show_color_picker.set(false),
                }
            }
        }
    }
}

/// A name in a tint of its color.
#[component]
pub fn TintedPill(color: String, gap: Option<&'static str>, children: Element) -> Element {
    rsx! {
        Pill {
            size: PillSize::Sm,
            class: "font-medium border cursor-pointer",
            color,
            background_color: TINTED_PILL_FILL,
            border_color: TINTED_PILL_EDGE,
            gap,
            {children}
        }
    }
}
