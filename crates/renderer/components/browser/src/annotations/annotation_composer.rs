//! The list of annotations under the page, which takes the place of the one note once something is marked.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::js::{self, first_units};
use kangentic_shared_types::BrowserAnnotationItem;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::badges::count_badge::{CountBadge, CountBadgeSize, CountBadgeVariant};
use kangentic_ui_common::list_keys::unique_keys;
use kangentic_ui_common::overlays::overlay_popover::OverlayPopover;
use kangentic_ui_common::overlays::popover_position::{
    PopoverOptions, PopoverVertical, use_popover_position,
};
use kangentic_ui_common::page::{self, use_element_ref};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{
    CHEVRON_DOWN, CHEVRON_RIGHT, LOADER_CIRCLE, PENCIL, SEND, SQUARE_MOUSE_POINTER, TRASH_2, X,
};
use kangentic_ui_stores_board::screen::use_effect_on;
use kangentic_ui_utils_text::look::tooltip::tip_label;
use url::Url;
use web_sys::Element as WebElement;

use super::annotation_model::{is_element, item_id};
use super::use_browser_annotations::AnnotationRowView;
use crate::page_parts::{focus_in_place, goes_into, has_focus_inside};

/// Four rows and their padding: the tallest the list grows before it scrolls.
pub const ROWS_MAX_HEIGHT: f64 = 148.0;
/// One row and its padding, so that the active note is always there.
const ROWS_MIN_HEIGHT: f64 = 42.0;
/// What is around the list: the address bar (41), the header (30) and the bottom row (51).
const PANE_CHROME_HEIGHT: f64 = 122.0;

/// How tall the list may grow in a pane this tall. The page keeps 120 px or 40% of the pane, whichever is more.
#[must_use]
pub fn annotation_rows_max_height(pane_height: f64) -> f64 {
    if pane_height <= 0.0 {
        return ROWS_MAX_HEIGHT;
    }
    let page_floor = (pane_height * 0.4).max(120.0);
    let room = pane_height - PANE_CHROME_HEIGHT - page_floor;
    js::round(room.clamp(ROWS_MIN_HEIGHT, ROWS_MAX_HEIGHT))
}

/// The attribute of each note, by which the pane's keys know one.
pub const ANNOTATION_NOTE_ATTRIBUTE: &str = "data-annotation-note";

/// Finds the open item lists, which stand at the end of the page.
pub(crate) const ITEM_LISTS: &str = r#"[data-testid^="annotation-item-list-"]"#;

/// Where an annotation was made, short enough for a tip: `localhost:5173/billing`.
fn page_label(url: &str) -> String {
    let Ok(parsed) = Url::parse(url) else {
        return url.to_owned();
    };
    let host = parsed.host_str().unwrap_or_default();
    let port = parsed
        .port()
        .map(|port| format!(":{port}"))
        .unwrap_or_default();
    let path = parsed.path();
    format!("{host}{port}{}", if path == "/" { "" } else { path })
}

/// The field of each note that is shown, by the id of its annotation.
#[derive(Clone, Default)]
struct NoteFields(Rc<RefCell<HashMap<String, WebElement>>>);

impl PartialEq for NoteFields {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// What the rows tell the pane.
#[derive(Clone, Copy, PartialEq)]
pub struct AnnotationCalls {
    pub select: Callback<String>,
    /// The annotation, and its note as it is now.
    pub change_note: Callback<(String, String)>,
    pub next: Callback<()>,
    pub remove: Callback<String>,
    /// The annotation, and its item.
    pub remove_item: Callback<(String, String)>,
    pub hover_annotation: Callback<Option<String>>,
    pub hover_item: Callback<Option<String>>,
}

#[component]
pub fn AnnotationComposer(
    rows: Vec<AnnotationRowView>,
    can_start_next: bool,
    at_cap: bool,
    /// Mark is on: the active row shows also while the list is folded.
    mode_active: bool,
    /// How tall the list may grow before it scrolls: [`annotation_rows_max_height`].
    rows_max_height: f64,
    sending: bool,
    sendable_count: usize,
    calls: AnnotationCalls,
    /// The mouse came over an item list, or went from it out of the pane.
    onhoverlist: Callback<bool>,
    onclear: EventHandler<()>,
    onsend: EventHandler<()>,
    /// The active note just took the keyboard. A push-to-talk hold may follow it there.
    onactivenotefocused: Callback<WebElement>,
) -> Element {
    let mut open = use_signal(|| true);
    let is_open = open();
    let fields = use_hook(NoteFields::default);
    let active_row = rows.iter().find(|row| row.active);
    // The active note takes the keyboard when another annotation becomes active, and only while the user works in
    // this pane. A draft that comes back with a pane an agent opened takes it from nobody.
    use_effect_on(active_row.map(|row| row.id.clone()), {
        let fields = fields.clone();
        move |active_id| {
            let field = active_id
                .as_ref()
                .and_then(|id| fields.0.borrow().get(id).cloned());
            let Some(field) = field else {
                return;
            };
            let pane = field
                .closest("[data-testid=\"browser-pane\"]")
                .ok()
                .flatten();
            if !pane.is_some_and(|pane| has_focus_inside(&pane)) {
                return;
            }
            if page::focused().as_ref() != Some(&field) {
                focus_in_place(&field);
            }
            onactivenotefocused.call(field);
        }
    });
    let visible_rows: Vec<AnnotationRowView> = if is_open {
        rows.clone()
    } else {
        active_row
            .filter(|_| mode_active)
            .cloned()
            .into_iter()
            .collect()
    };
    let next_number = rows.len() + 1;
    let holds_something =
        |row: &&AnnotationRowView| !js::trim(&row.note).is_empty() || !row.items.is_empty();
    let count = rows.iter().filter(holds_something).count();
    let cap_tip = if at_cap {
        t!("20 annotations is the most one send carries. Send these, then start again.")
    } else {
        String::new()
    };
    let send_tip = tip_label(
        !sending && sendable_count == 0,
        Some(&t!("Add a note or a mark to send")),
        Some(&t!("Send every annotation")),
    )
    .to_owned();
    rsx! {
        div {
            class: "flex flex-col flex-shrink-0 border-t border-edge bg-surface",
            "data-testid": "annotation-composer",
            Tooltip {
                label: cap_tip,
                draw: move |tip: Vec<Attribute>| rsx! {
                    button {
                        r#type: "button",
                        onclick: move |_| open.toggle(),
                        class: "flex items-center gap-1.5 h-[30px] px-3 text-xs font-semibold text-fg-muted hover:text-fg border-b border-edge",
                        "aria-expanded": "{is_open}",
                        "data-testid": "annotation-header",
                        ..tip,
                        if is_open {
                            Icon { icon: CHEVRON_DOWN, size: 14.0 }
                        } else {
                            Icon { icon: CHEVRON_RIGHT, size: 14.0 }
                        }
                        {t!("Annotations")}
                        CountBadge {
                            count,
                            variant: CountBadgeVariant::Tinted,
                            size: CountBadgeSize::Pill,
                            class: "text-fg-muted",
                            test_id: "annotation-count",
                        }
                    }
                },
            }
            if !visible_rows.is_empty() {
                div {
                    class: "flex flex-col gap-1 px-2 py-1.5 overflow-y-auto",
                    max_height: "{rows_max_height}px",
                    "data-testid": "annotation-rows",
                    "data-compact": if rows_max_height < ROWS_MAX_HEIGHT { "true" } else { "false" },
                    for row in visible_rows {
                        AnnotationRow {
                            key: "{row.id}",
                            fields: fields.clone(),
                            can_start_next,
                            made_on: page_label(&row.url),
                            calls,
                            onhoverlist,
                            row,
                        }
                    }
                    if is_open && can_start_next {
                        Tooltip {
                            label: t!("Start the next annotation. Enter in a note does the same."),
                            draw: move |tip: Vec<Attribute>| rsx! {
                                button {
                                    r#type: "button",
                                    onclick: move |_| calls.next.call(()),
                                    class: "flex items-center gap-2 h-[30px] flex-shrink-0 px-2 rounded-md border border-dashed border-edge-input text-xs text-fg-muted hover:text-fg hover:border-fg-faint",
                                    "data-testid": "annotation-new",
                                    ..tip,
                                    span { class: "inline-flex items-center justify-center w-[18px] h-[18px] rounded-[3px] border border-dashed border-fg-faint text-[11px] font-bold",
                                        "{next_number}"
                                    }
                                    span { class: "pl-2", {t!("New annotation")} }
                                }
                            },
                        }
                    }
                }
            }
            div { class: "flex items-center justify-end gap-2 px-2 py-2 border-t border-edge",
                button {
                    r#type: "button",
                    onclick: move |_| onclear.call(()),
                    disabled: sending,
                    class: "flex items-center gap-1.5 h-[34px] px-3 rounded border border-edge-input text-[13px] text-fg-muted hover:text-fg hover:bg-surface-hover disabled:opacity-50",
                    "data-testid": "annotation-clear",
                    Icon { icon: TRASH_2, size: 13.0 }
                    {t!("Clear", context: "Action")}
                }
                Tooltip {
                    label: send_tip,
                    keys: (sendable_count > 0).then(|| "browser.sendAnnotations".to_owned()),
                    draw: move |tip: Vec<Attribute>| rsx! {
                        button {
                            r#type: "button",
                            onclick: move |_| onsend.call(()),
                            disabled: sending || sendable_count == 0,
                            class: "flex items-center justify-center gap-1.5 h-[34px] min-w-[104px] px-[18px] rounded bg-accent-emphasis hover:bg-accent text-[13px] font-semibold text-accent-on disabled:opacity-50",
                            "data-testid": "browser-send",
                            ..tip,
                            if sending {
                                Icon { icon: LOADER_CIRCLE, size: 13.0, class: "animate-spin" }
                            } else {
                                Icon { icon: SEND, size: 13.0 }
                            }
                            {t!("Send")}
                        }
                    },
                }
            }
        }
    }
}

#[component]
fn AnnotationRow(
    row: AnnotationRowView,
    fields: NoteFields,
    can_start_next: bool,
    /// Where the annotation was made, for the tip of "Not on page".
    made_on: String,
    calls: AnnotationCalls,
    onhoverlist: Callback<bool>,
) -> Element {
    let AnnotationRowView {
        id,
        number,
        note,
        active,
        on_page,
        items,
        ..
    } = row;
    use_drop({
        let (fields, id) = (fields.clone(), id.clone());
        move || drop(fields.0.borrow_mut().remove(&id))
    });
    // The key of a row is its annotation, so it is the same one for good.
    let kept_id = use_hook(|| CopyValue::new(id));
    let id = move || kept_id.cloned();
    let badge_class = match (on_page, active) {
        (false, _) => "border border-edge-input text-fg-muted",
        (true, true) => "bg-accent-emphasis text-accent-on",
        (true, false) => {
            "bg-surface-hover text-fg group-hover:bg-fg-faint group-hover:text-surface"
        }
    };
    let note_class = if active {
        "bg-surface-input border border-accent/60 text-fg"
    } else {
        "bg-transparent border border-transparent text-fg"
    };
    let away_class = if on_page { "" } else { "text-fg-muted" };
    // Enter starts the next annotation. With Ctrl or Cmd it is the pane's Send key, and a text that is being
    // composed keeps its own.
    let keydown = move |event: KeyboardEvent| {
        let held = event.modifiers();
        let is_plain = !(held.shift() || held.ctrl() || held.meta() || held.alt());
        if event.key() != Key::Enter
            || !is_plain
            || event.is_composing()
            || page::is_prevented(&event)
        {
            return;
        }
        event.prevent_default();
        if can_start_next {
            calls.next.call(());
        }
    };
    rsx! {
        div {
            class: "group flex items-center gap-2 h-[30px] flex-shrink-0 px-2 rounded-md bg-surface-raised",
            onmouseenter: move |_| calls.hover_annotation.call(Some(id())),
            onmouseleave: move |event| {
                if !goes_into(&event, &format!("[data-testid=\"annotation-item-list-{number}\"]")) {
                    calls.hover_annotation.call(None);
                }
            },
            "data-testid": "annotation-row-{number}",
            "data-active": if active { "true" } else { "false" },
            "data-on-page": if on_page { "true" } else { "false" },
            button {
                r#type: "button",
                onclick: move |_| calls.select.call(id()),
                class: "inline-flex items-center justify-center w-[18px] h-[18px] flex-shrink-0 rounded-[3px] text-[11px] font-bold {badge_class}",
                "aria-label": t!("Annotation {number}", number = number),
                "data-testid": "annotation-number-{number}",
                "{number}"
            }
            input {
                onmounted: move |event| {
                    if let Some(field) = page::mounted(&event) {
                        fields.0.borrow_mut().insert(id(), field);
                    }
                },
                r#type: "text",
                value: note,
                onfocusin: move |_| calls.select.call(id()),
                oninput: move |event| calls.change_note.call((id(), event.value())),
                onkeydown: keydown,
                placeholder: if active { t!("What should change here?") } else { String::new() },
                spellcheck: "true",
                class: "flex-1 min-w-0 h-6 px-2 rounded text-xs focus:outline-none {note_class} {away_class}",
                "aria-label": t!("Note for annotation {number}", number = number),
                "data-annotation-note": "",
                "data-testid": "annotation-note-{number}",
            }
            if !on_page {
                Tooltip {
                    label: t!("Made on {madeOn}. Still sent, with the capture taken there.", madeOn = made_on),
                    draw: move |tip: Vec<Attribute>| rsx! {
                        span {
                            class: "flex-shrink-0 text-xs text-fg-muted",
                            "data-testid": "annotation-not-on-page-{number}",
                            ..tip,
                            {t!("Not on page")}
                        }
                    },
                }
            }
            if !items.is_empty() {
                AnnotationItemList {
                    number,
                    items,
                    onremoveitem: move |item| calls.remove_item.call((id(), item)),
                    onhoveritem: calls.hover_item,
                    onenter: move |()| {
                        calls.hover_annotation.call(Some(id()));
                        onhoverlist.call(true);
                    },
                    onleave: move |event| {
                        if !goes_into(&event, &format!("[data-testid=\"annotation-row-{number}\"]")) {
                            calls.hover_annotation.call(None);
                        }
                        if !goes_into(&event, "[data-testid=\"browser-pane\"]") {
                            onhoverlist.call(false);
                        }
                    },
                }
            }
            Tooltip {
                label: t!("Remove this annotation"),
                draw: move |tip: Vec<Attribute>| rsx! {
                    button {
                        r#type: "button",
                        onclick: move |_| calls.remove.call(id()),
                        class: "flex-shrink-0 p-[3px] rounded text-fg-muted hover:text-fg hover:bg-surface-hover",
                        "aria-label": t!("Remove annotation {number}", number = number),
                        "data-testid": "annotation-remove-{number}",
                        ..tip,
                        Icon { icon: X, size: 12.0 }
                    }
                },
            }
        }
    }
}

/// An item in words: `button "Save"`.
fn describe(item: &BrowserAnnotationItem) -> String {
    let element = match item {
        BrowserAnnotationItem::Element { element, .. } => element,
        BrowserAnnotationItem::Drawing { strokes, .. } => {
            return t!(
                "{strokeCount, plural, one {Drawing, # stroke} other {Drawing, # strokes}}",
                strokeCount = strokes.len()
            );
        }
        // The original throws here, and the pane is gone with it.
        BrowserAnnotationItem::Unknown(_) => return String::new(),
    };
    let role = element.role.clone().filter(|role| !role.is_empty());
    let kind = role.unwrap_or_else(|| element.tag_name.to_lowercase());
    let name = js::trim(element.accessible_name.as_deref().unwrap_or_default());
    if name.is_empty() {
        kind
    } else if js::length(name) > 40 {
        format!("{kind} \"{}...\"", first_units(name, 40))
    } else {
        format!("{kind} \"{name}\"")
    }
}

/// What a row holds, as an icon and a number for each kind. It opens a list in which one item can go while the
/// rest stay, and which shows the item under the pointer alone on the page.
#[component]
pub fn AnnotationItemList(
    number: usize,
    items: Vec<BrowserAnnotationItem>,
    onremoveitem: EventHandler<String>,
    onhoveritem: Callback<Option<String>>,
    /// The mouse came over the open list. For the user it is a part of its row and its pane.
    onenter: EventHandler<()>,
    onleave: EventHandler<MouseEvent>,
) -> Element {
    let mut open = use_signal(|| false);
    let is_open = open();
    let trigger = use_element_ref();
    let menu = use_element_ref();
    let options = PopoverOptions {
        prefer_vertical: PopoverVertical::Above,
        ..PopoverOptions::FIXED
    };
    let placement = use_popover_position(&trigger, &menu, is_open, options);
    let element_count = items.iter().filter(|item| is_element(item)).count();
    let drawing_count = items.len() - element_count;
    // An item of an unknown kind has no id.
    let keys = unique_keys(items.iter().map(|item| item_id(item).unwrap_or_default()));
    page::use_outside_press(is_open, [&menu, &trigger], move || open.set(false));
    page::use_escape(is_open, move |event| {
        event.stop_propagation();
        open.set(false);
    });
    use_effect_on(is_open, move |is_open| {
        if !is_open {
            onhoveritem.call(None);
        }
    });
    let hears = vec![
        dioxus_elements::events::onmouseenter(move |_: MouseEvent| onenter.call(())),
        dioxus_elements::events::onmouseleave(move |event: MouseEvent| onleave.call(event)),
    ];
    rsx! {
        button {
            onmounted: move |event| trigger.keep(&event),
            r#type: "button",
            onclick: move |_| open.toggle(),
            class: "flex flex-shrink-0 items-center gap-1 h-6 px-1.5 rounded bg-surface-hover/60 text-xs text-fg-muted hover:text-fg hover:bg-surface-hover",
            "aria-label": t!("What annotation {number} holds", number = number),
            "aria-expanded": "{is_open}",
            "data-testid": "annotation-items-{number}",
            if element_count > 0 {
                span { class: "flex items-center gap-0.5",
                    Icon { icon: SQUARE_MOUSE_POINTER, size: 13.0 }
                    "{element_count}"
                }
            }
            if drawing_count > 0 {
                span { class: "flex items-center gap-0.5",
                    Icon { icon: PENCIL, size: 13.0 }
                    "{drawing_count}"
                }
            }
            Icon { icon: CHEVRON_DOWN, size: 12.0 }
        }
        OverlayPopover {
            open: is_open,
            popover: menu,
            portal: true,
            transform_origin: placement.center_origin(),
            class: "fixed z-[2147483646] min-w-[220px] max-w-[320px] max-h-[min(280px,var(--popover-available-height,280px))] overflow-y-auto rounded-md border border-edge bg-surface-raised p-1 shadow-lg",
            role: "menu",
            attributes: hears,
            "data-testid": "annotation-item-list-{number}",
            for (key, item) in keys.into_iter().zip(items) {
                AnnotationItem {
                    key: "{key}",
                    item,
                    onremoveitem,
                    onhoveritem,
                }
            }
        }
    }
}

/// A line of the list. The original draws it in the list itself.
#[component]
fn AnnotationItem(
    item: BrowserAnnotationItem,
    onremoveitem: EventHandler<String>,
    onhoveritem: Callback<Option<String>>,
) -> Element {
    let item_label = describe(&item);
    let icon = if is_element(&item) {
        SQUARE_MOUSE_POINTER
    } else {
        PENCIL
    };
    let id = item_id(&item).unwrap_or_default().to_owned();
    let hovered = id.clone();
    let removed = id.clone();
    rsx! {
        div {
            class: "flex items-center gap-2 h-7 px-2 rounded text-xs text-fg hover:bg-surface-hover",
            onmouseenter: move |_| onhoveritem.call(Some(hovered.clone())),
            onmouseleave: move |_| onhoveritem.call(None),
            "data-testid": "annotation-item-{id}",
            Icon { icon, size: 13.0, class: "text-fg-muted" }
            span { class: "flex-1 min-w-0 truncate", {item_label.clone()} }
            button {
                r#type: "button",
                onclick: move |_| onremoveitem.call(removed.clone()),
                class: "p-[3px] rounded text-fg-muted hover:text-fg hover:bg-surface",
                "aria-label": t!("Remove {itemLabel}", itemLabel = item_label),
                "data-testid": "annotation-item-remove-{id}",
                Icon { icon: X, size: 12.0 }
            }
        }
    }
}
