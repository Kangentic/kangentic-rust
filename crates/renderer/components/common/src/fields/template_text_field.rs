//! A text field that draws `{{variables}}` as chips and lists them while one is typed.
//!
//! The text area's own text cannot be seen. An element under it, the mirror, draws the same text with the
//! chips, in the same font and with the same padding, so each letter is where the caret expects it.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::js::is_space;
use kangentic_shared_domain::templates::{TaskTemplateContext, template_vars_for};
use wasm_bindgen::JsCast;
use web_sys::{HtmlElement, HtmlTextAreaElement};

use crate::Tooltip;
use crate::fields::template_variable_picker::TemplateVariable;
use crate::outside::{TemplateVariableTrigger, use_outside};
use crate::page::{self, ElementRef, use_element_ref};

const LAYER_CLASS: &str = "w-full px-3 py-1.5 text-sm font-sans leading-5 tracking-normal whitespace-pre-wrap break-words resize-none";
const MONO_LAYER_CLASS: &str = "w-full px-3 py-1.5 text-xs font-mono leading-5 tracking-normal whitespace-pre-wrap break-words resize-none";
const ROW_HEIGHT_PX: u32 = 20;
const VERTICAL_PADDING_PX: u32 = 12;

/// Puts a chip where the caret is. The field sets it, and whoever made the value calls it:
/// `React.RefObject<TemplateTextFieldInsert | null>`.
pub type TemplateTextFieldInsert = CopyValue<Option<Callback<String>>>;

/// A chip may be a pixel wider than its text where nothing or a space is beside it.
fn can_pad_into(neighbour: Option<char>) -> bool {
    neighbour.is_none_or(is_space)
}

/// The chip, with a space after it unless the text has one there. `insert_end` counts UTF-16 units.
fn chip_with_trailing_space(value: &str, insert_end: usize, chip: &str) -> String {
    let next = value.encode_utf16().nth(insert_end);
    let has_space = next.is_some_and(|unit| char::from_u32(unit.into()).is_some_and(is_space));
    let space = if has_space { "" } else { " " };
    format!("{chip}{space}")
}

fn unknown_variables_notice(count: usize, variable_names: &str) -> String {
    t!(
        "{count, plural, one {Unknown variable: {variableNames}. It will be sent as written.} other {Unknown variables: {variableNames}. They will be sent as written.}}",
        count = count,
        variableNames = variable_names
    )
}

fn text_area(field: &ElementRef) -> Option<HtmlTextAreaElement> {
    field.get()?.dyn_into().ok()
}

/// The ends of the selection, in UTF-16 units.
fn selection(field: &HtmlTextAreaElement) -> (Option<usize>, Option<usize>) {
    let place = |end: Result<Option<u32>, _>| end.ok().flatten().map(|end| end as usize);
    (place(field.selection_start()), place(field.selection_end()))
}

/// Makes the field as high as its text, up to this many rows.
fn grow_to_fit(field: &ElementRef, max_rows: u32) {
    let Some(element) = field
        .get()
        .and_then(|field| field.dyn_into::<HtmlElement>().ok())
    else {
        return;
    };
    // Setting a height fails only for a style that cannot change.
    let _ = element.style().set_property("height", "auto");
    let capped = element
        .scroll_height()
        .min((max_rows * ROW_HEIGHT_PX + VERTICAL_PADDING_PX).cast_signed());
    let _ = element
        .style()
        .set_property("height", &format!("{capped}px"));
}

#[component]
pub fn TemplateTextField(
    #[props(into)] value: String,
    onchange: EventHandler<String>,
    /// Knows the variables of this kind of template, unless there are `variables`.
    context: Option<TaskTemplateContext>,
    variables: Option<Vec<TemplateVariable>>,
    #[props(default)] mono: bool,
    /// Enter leaves the field, and a pasted line break becomes a space.
    #[props(default)]
    single_line: bool,
    #[props(into)] test_id: String,
    #[props(default = 3)] rows: u32,
    #[props(into)] placeholder: Option<String>,
    #[props(into)] aria_label: Option<String>,
    insert: Option<TemplateTextFieldInsert>,
    /// Grows with its text up to this many rows. A single line has three.
    grow_max_rows: Option<u32>,
    #[props(default)] disabled: bool,
    onblur: Option<EventHandler<()>>,
    /// Takes the height that is left.
    #[props(default)]
    fill: bool,
    /// A control is joined to its right end.
    #[props(default)]
    joined_right: bool,
    end_adornment: Option<Element>,
) -> Element {
    let outside = use_outside();
    let textarea = use_element_ref();
    let mirror = use_element_ref();
    let mut trigger = use_signal(|| None::<TemplateVariableTrigger>);
    let mut stored_active_index = use_signal(|| 0_usize);

    let max_grow_rows = grow_max_rows.or(single_line.then_some(3));
    let shown_value = value.clone();
    use_effect({
        let textarea = textarea.clone();
        use_reactive!(|shown_value, max_grow_rows| {
            let _ = shown_value;
            if let Some(max_rows) = max_grow_rows {
                grow_to_fit(&textarea, max_rows);
            }
        })
    });

    let available = variables.unwrap_or_else(|| {
        let of_context =
            context.map(|context| template_vars_for(context).map(Into::into).collect());
        of_context.unwrap_or_default()
    });
    let is_known = |name: &str| available.iter().any(|variable| variable.name == name);
    let segments = outside.split_template_segments(&value);
    let unknown: Vec<&str> = segments
        .iter()
        .filter_map(|segment| segment.variable.as_deref())
        .filter(|name| !is_known(name))
        .collect();
    let unknown =
        (!unknown.is_empty()).then(|| unknown_variables_notice(unknown.len(), &unknown.join(", ")));
    let matches: Vec<TemplateVariable> = trigger().map_or_else(Vec::new, |trigger| {
        let query = trigger.query.to_lowercase();
        let found = available
            .iter()
            .filter(|variable| variable.name.to_lowercase().contains(&query));
        found.cloned().collect()
    });
    let active_index = if stored_active_index() < matches.len() {
        stored_active_index()
    } else {
        0
    };

    let change = use_callback(move |next: String| {
        onchange.call(if single_line {
            next.replace("\r\n", " ").replace('\n', " ")
        } else {
            next
        });
    });
    let refresh_trigger = use_callback({
        let (outside, textarea) = (outside.clone(), textarea.clone());
        move |()| {
            if let Some(field) = text_area(&textarea) {
                let (start, end) = selection(&field);
                trigger.set(outside.template_variable_trigger(
                    &field.value(),
                    start.unwrap_or_default(),
                    end.unwrap_or_default(),
                ));
            }
        }
    });
    page::use_selection_change(&textarea, move || refresh_trigger.call(()));

    // Puts the chip in place of a part of the text, and the caret after it.
    let replace = use_callback({
        let (outside, textarea, value) = (outside.clone(), textarea.clone(), value.clone());
        move |(start, end, chip): (usize, usize, String)| {
            let chip = chip_with_trailing_space(&value, end, &chip);
            let next = outside.splice_at_range(&value, start, end, &chip);
            change.call(next.text);
            trigger.set(None);
            let textarea = textarea.clone();
            page::next_frame(move || {
                if let Some(field) = text_area(&textarea) {
                    page::focus(&field);
                    let cursor = u32::try_from(next.cursor).unwrap_or(u32::MAX);
                    // Fails only for a field with no text in it.
                    let _ = field.set_selection_range(cursor, cursor);
                }
            });
        }
    });
    let accept = use_callback(move |chip: String| {
        let place = trigger();
        if let Some(place) = place {
            replace.call((place.range_start, place.range_end, chip));
        }
    });
    let insert_at_caret = use_callback({
        let (textarea, value) = (textarea.clone(), value.clone());
        move |chip: String| {
            let Some(field) = text_area(&textarea) else {
                change.call(format!("{value}{chip} "));
                return;
            };
            let length = value.encode_utf16().count();
            let (start, end) = selection(&field);
            replace.call((start.unwrap_or(length), end.unwrap_or(length), chip));
        }
    });
    if let Some(mut insert) = insert {
        insert.set(Some(insert_at_caret));
    }
    use_drop(move || {
        // The one who made it can be gone by now.
        if let Some(mut insert) = insert
            && let Ok(mut place) = insert.try_write()
        {
            *place = None;
        }
    });

    let handle_key = use_callback({
        let textarea = textarea.clone();
        let chips: Vec<String> = matches
            .iter()
            .map(|variable| variable.chip.clone())
            .collect();
        move |event: KeyboardEvent| {
            let key = event.key();
            if chips.is_empty() {
                if single_line && key == Key::Enter {
                    event.prevent_default();
                    if let Some(field) = text_area(&textarea) {
                        // Fails only for an element that is not in a page.
                        let _ = field.blur();
                    }
                }
                return;
            }
            match key {
                Key::Escape => {
                    event.prevent_default();
                    page::stop(&event);
                    trigger.set(None);
                }
                Key::ArrowDown => {
                    event.prevent_default();
                    stored_active_index.set((active_index + 1) % chips.len());
                }
                Key::ArrowUp => {
                    event.prevent_default();
                    stored_active_index.set((active_index + chips.len() - 1) % chips.len());
                }
                Key::Enter | Key::Tab => {
                    event.prevent_default();
                    if let Some(chip) = chips.get(active_index) {
                        accept.call(chip.clone());
                    }
                }
                _ => {}
            }
        }
    });

    let layer = if mono { MONO_LAYER_CLASS } else { LAYER_CLASS };
    let neighbours: Vec<(Option<char>, Option<char>)> = (0..segments.len())
        .map(|index| {
            let before = index.checked_sub(1).and_then(|before| segments.get(before));
            let after = segments.get(index + 1);
            (
                before.and_then(|segment| segment.text.chars().last()),
                after.and_then(|segment| segment.text.chars().next()),
            )
        })
        .collect();
    let pieces = segments.iter().zip(neighbours).map(|(segment, (before, after))| {
        let text = segment.text.clone();
        let Some(name) = segment.variable.clone() else {
            return rsx! {
                span { {text} }
            };
        };
        let known = is_known(&name);
        let look = [
            "rounded py-[1px]",
            if can_pad_into(before) { "pl-px -ml-px" } else { "" },
            if can_pad_into(after) { "pr-px -mr-px" } else { "" },
            if known {
                "bg-accent/15 text-accent"
            } else {
                "bg-warning/15 text-warning"
            },
        ];
        rsx! {
            span {
                "data-template-variable": name,
                "data-known": "{known}",
                class: look.into_iter().filter(|class| !class.is_empty()).collect::<Vec<_>>().join(" "),
                {text}
            }
        }
    });
    let frame = [
        if joined_right { "rounded-r-none" } else { "" },
        if end_adornment.is_some() {
            "[&>textarea]:pr-8 [&>div]:pr-8"
        } else {
            ""
        },
        if fill { "h-full" } else { "" },
    ]
    .join(" ");
    let ends_with_line_break = value.ends_with('\n');
    let is_picking = !matches.is_empty();
    rsx! {
        div { class: if fill { "flex min-h-0 flex-1 flex-col gap-1" } else { "flex flex-col gap-1" },
            // The list is placed under this box, not under the notice.
            div {
                class: "relative",
                class: if fill { "min-h-0 flex-1" },
                class: if disabled { "opacity-50" },
                "data-testid": "{test_id}-body",
                div { class: "relative overflow-hidden rounded border border-edge-input bg-surface-control focus-within:border-accent {frame}",
                    div {
                        onmounted: {
                            let mirror = mirror.clone();
                            move |event| mirror.keep(&event)
                        },
                        "aria-hidden": "true",
                        "data-testid": "{test_id}-mirror",
                        class: "{layer} pointer-events-none absolute inset-0 overflow-hidden text-fg-tertiary",
                        {pieces}
                        // A line break at the end takes no line here, and does in the text area.
                        if ends_with_line_break {
                            span { "\u{200b}" }
                        }
                    }
                    textarea {
                        onmounted: {
                            let textarea = textarea.clone();
                            move |event| textarea.keep_text_area(&event)
                        },
                        "data-testid": "{test_id}",
                        "aria-label": aria_label,
                        value,
                        rows: if max_grow_rows.is_some() { "1".to_owned() } else { rows.to_string() },
                        placeholder,
                        disabled,
                        oninput: move |event| {
                            change.call(event.value());
                            refresh_trigger.call(());
                        },
                        onclick: move |_| refresh_trigger.call(()),
                        onkeydown: move |event| handle_key.call(event),
                        onscroll: {
                            let (mirror, textarea) = (mirror.clone(), textarea.clone());
                            move |_| {
                                if let Some((mirror, textarea)) = mirror.get().zip(textarea.get()) {
                                    page::scroll_like(&mirror, &textarea);
                                }
                            }
                        },
                        onfocusout: move |_| {
                            trigger.set(None);
                            if let Some(onblur) = onblur {
                                onblur.call(());
                            }
                        },
                        class: "{layer} relative block bg-transparent text-transparent caret-fg-tertiary placeholder-fg-muted focus:outline-none overflow-y-auto",
                        class: if fill { "h-full" },
                    }
                    if let Some(end_adornment) = end_adornment {
                        span { class: "absolute right-2 top-[7px] flex", {end_adornment} }
                    }
                }
                if is_picking {
                    div {
                        "data-testid": "{test_id}-inline-picker",
                        class: "absolute left-0 right-0 top-full z-50 mt-1 max-h-56 overflow-y-auto rounded-lg border border-edge bg-surface py-1 shadow-xl",
                        for (index , variable) in matches.into_iter().enumerate() {
                            button {
                                key: "{variable.name}",
                                r#type: "button",
                                "data-testid": "{test_id}-inline-option",
                                "data-name": variable.name.clone(),
                                "data-active": if index == active_index { "true" } else { "false" },
                                onmousedown: {
                                    let chip = variable.chip.clone();
                                    move |event| {
                                        event.prevent_default();
                                        accept.call(chip.clone());
                                    }
                                },
                                onmouseenter: move |_| stored_active_index.set(index),
                                class: "flex w-full cursor-pointer flex-col gap-0.5 px-3 py-1.5 text-left",
                                class: if index == active_index { "bg-surface-hover" },
                                span { class: "font-mono text-xs text-fg", {variable.chip.clone()} }
                                Tooltip {
                                    label: variable.description.show(),
                                    draw: move |tip: Vec<Attribute>| rsx! {
                                        span { class: "line-clamp-1 text-[11px] text-fg-faint", ..tip, {variable.description.show()} }
                                    },
                                }
                            }
                        }
                    }
                }
            }
            if let Some(unknown) = unknown {
                span {
                    "data-testid": "{test_id}-unknown",
                    class: "text-[11px] text-warning",
                    {unknown}
                }
            }
        }
    }
}
