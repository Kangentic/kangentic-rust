//! The text area for a task's description: Markdown keys, pasted HTML as Markdown, `@` files and a preview.

use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_content::keybindings::combo_match::ComboKeyState;
use kangentic_shared_content::keybindings::registry::effective_combo;
use kangentic_ui_kit::icon::{EYE, PAPERCLIP, PEN_LINE};
use kangentic_ui_kit::{INERT, Icon};
use kangentic_ui_utils_board::keybindings::{ComboEvent, matches_combo};
use kangentic_ui_utils_text::markdown_editing::{
    MarkdownEdit, TextArea, apply_textarea_edit, continue_list_on_enter, indent_list_selection,
    link_from_pasted_url, link_selection, should_convert_pasted_html, toggle_wrap,
};
use kangentic_ui_utils_text::markdown_paste_html::convert_html_to_markdown;
use wasm_bindgen::JsCast;
use web_sys::{HtmlDocument, HtmlTextAreaElement};

use crate::description_mention_menu::DescriptionMentionMenu;
use crate::markdown_renderer::MarkdownRenderer;
use crate::outside::{DescriptionMentionsOptions, use_outside};
use crate::page::{self, ElementRef, WebEvent, use_element_ref};

/// A text area of the page, for the edits of `markdown_editing`.
struct PageTextArea(HtmlTextAreaElement);

impl PageTextArea {
    fn of(field: &ElementRef) -> Option<Self> {
        field.get()?.dyn_into().ok().map(Self)
    }

    /// The ends of the selection, in UTF-16 units.
    fn selection(&self) -> (usize, usize) {
        let place = |end: Result<Option<u32>, _>| end.ok().flatten().unwrap_or_default() as usize;
        (
            place(self.0.selection_start()),
            place(self.0.selection_end()),
        )
    }

    /// `document.execCommand`, the one way to change the text that undo knows. The page hears of the new
    /// text through `input`, before this returns.
    fn command(name: &str, value: &str) -> bool {
        let document =
            page::document().and_then(|document| document.dyn_into::<HtmlDocument>().ok());
        document.is_some_and(|document| {
            document
                .exec_command_with_show_ui_and_value(name, false, value)
                .unwrap_or(false)
        })
    }
}

impl TextArea for PageTextArea {
    fn focus(&self) {
        page::focus(&self.0);
    }

    fn value(&self) -> String {
        self.0.value()
    }

    fn set_selection_range(&self, start: usize, end: usize) {
        let place = |place: usize| u32::try_from(place).unwrap_or(u32::MAX);
        // Fails only for a field with no text in it.
        let _ = self.0.set_selection_range(place(start), place(end));
    }

    fn insert_text(&self, text: &str) -> bool {
        Self::command("insertText", text)
    }

    fn delete_selection(&self) -> bool {
        Self::command("delete", "")
    }

    fn select_on_next_frame(&self, start: usize, end: usize) {
        let field = Self(self.0.clone());
        page::next_frame(move || {
            field.focus();
            field.set_selection_range(start, end);
        });
    }
}

/// What a key does to the Markdown.
fn edit_for_key(
    key: &ComboKeyState,
    is_mac: bool,
    value: &str,
    (start, end): (usize, usize),
) -> Option<MarkdownEdit> {
    let is_plain = !(key.ctrl_key || key.meta_key || key.alt_key);
    if key.key == "Enter" && !key.shift_key && is_plain && start == end {
        let edit = continue_list_on_enter(value, start);
        if edit.is_some() {
            return edit;
        }
    }
    if key.key == "Tab" && is_plain {
        return indent_list_selection(value, start, end, key.shift_key);
    }
    // These keys are fixed, so the user's own do not matter.
    let is_combo = |action_id| {
        matches_combo(
            ComboEvent::Key(key),
            effective_combo(action_id, None),
            is_mac,
        )
    };
    if is_combo("description.bold") {
        Some(toggle_wrap(value, start, end, "**"))
    } else if is_combo("description.italic") {
        Some(toggle_wrap(value, start, end, "_"))
    } else if is_combo("description.link") {
        Some(link_selection(value, start, end))
    } else {
        None
    }
}

fn key_state(event: &KeyboardEvent) -> ComboKeyState {
    let held = event.modifiers();
    ComboKeyState {
        key: event.key().to_string(),
        code: event.code().to_string(),
        ctrl_key: held.ctrl(),
        meta_key: held.meta(),
        alt_key: held.alt(),
        shift_key: held.shift(),
    }
}

#[component]
pub fn DescriptionEditor(
    #[props(into)] value: String,
    onchange: EventHandler<String>,
    /// Hears a paste first. When it prevents it, the editor leaves it alone.
    onpaste: Option<EventHandler<ClipboardEvent>>,
    #[props(into, default = "description".to_owned())] test_id: String,
    #[props(into)] placeholder: Option<String>,
    /// Gets the text area.
    textarea: Option<ElementRef>,
    /// The folder `@` looks in. Without one there is no menu.
    #[props(into)]
    mention_search_cwd: Option<String>,
    #[props(into, default)] class: String,
    #[props(default)] compact: bool,
) -> Element {
    let outside = use_outside();
    let placeholder = placeholder.unwrap_or_else(|| t!("Describe the task for the agent..."));
    let mut show_preview = use_signal(|| false);
    let own_textarea = use_element_ref();
    let textarea = textarea.unwrap_or(own_textarea);
    let paste_plain = use_hook(|| Rc::new(Cell::new(false)));
    // The callback stays the same one, so an edit that ends later still reaches the newest `onchange`.
    let change = use_callback(move |next: String| onchange.call(next));
    let is_previewing = show_preview();
    let mentions = outside.use_description_mentions(DescriptionMentionsOptions {
        value: value.clone(),
        onchange: change,
        search_folder: mention_search_cwd,
        disabled: is_previewing,
        textarea: textarea.clone(),
    });
    let follow_field = mentions.follow_field;
    page::use_selection_change(&textarea, move || follow_field.call(()));

    let toggle_preview = {
        let textarea = textarea.clone();
        move |_| {
            show_preview.toggle();
            if !show_preview() {
                let textarea = textarea.clone();
                page::next_frame(move || {
                    if let Some(field) = textarea.get() {
                        page::focus(&field);
                    }
                });
            }
        }
    };
    let handle_key = {
        let (outside, textarea, paste_plain) =
            (outside.clone(), textarea.clone(), paste_plain.clone());
        let handle_menu_key = mentions.handle_key;
        move |event: KeyboardEvent| {
            handle_menu_key.call(event.clone());
            if page::is_prevented(&event) {
                return;
            }
            let Some(field) = PageTextArea::of(&textarea) else {
                return;
            };
            let key = key_state(&event);
            let is_mac = outside.is_mac();
            let paste_plain_combo = effective_combo("description.pastePlain", None);
            paste_plain.set(matches_combo(
                ComboEvent::Key(&key),
                paste_plain_combo,
                is_mac,
            ));
            if paste_plain.get() {
                return;
            }
            if let Some(edit) = edit_for_key(&key, is_mac, &field.value(), field.selection()) {
                event.prevent_default();
                apply_textarea_edit(&field, &edit, |next| change.call(next));
            }
        }
    };
    let handle_paste = {
        let (textarea, paste_plain) = (textarea.clone(), paste_plain.clone());
        move |event: ClipboardEvent| {
            let is_plain = paste_plain.replace(false);
            if let Some(onpaste) = onpaste {
                onpaste.call(event.clone());
            }
            if page::is_prevented(&event) || is_plain {
                return;
            }
            let clipboard = event
                .web()
                .and_then(|event| event.dyn_into::<web_sys::ClipboardEvent>().ok())
                .and_then(|event| event.clipboard_data());
            let Some((clipboard, field)) = clipboard.zip(PageTextArea::of(&textarea)) else {
                return;
            };
            // A kind it does not have reads as nothing.
            let read = |kind| clipboard.get_data(kind).unwrap_or_default();
            let plain_text = read("text/plain").replace("\r\n", "\n").replace('\r', "\n");
            let html = read("text/html");
            let (start, end) = field.selection();
            if start != end
                && let Some(edit) = link_from_pasted_url(&field.value(), start, end, &plain_text)
            {
                event.prevent_default();
                apply_textarea_edit(&field, &edit, |next| change.call(next));
                return;
            }
            if html.is_empty() || !should_convert_pasted_html(&html) {
                return;
            }
            event.prevent_default();
            let insert = convert_html_to_markdown(&html).unwrap_or_else(|error| {
                let error = CaughtError {
                    name: Some("Error".to_owned()),
                    message: error.to_string(),
                    ..CaughtError::default()
                };
                outside.report_renderer_failure("description", "paste_markdown", &error);
                plain_text
            });
            let caret = start + insert.encode_utf16().count();
            let edit = MarkdownEdit {
                replace_start: start,
                replace_end: end,
                insert,
                selection_start: caret,
                selection_end: caret,
            };
            apply_textarea_edit(&field, &edit, |next| change.call(next));
        }
    };

    let toggle_look = if is_previewing {
        "border-accent/30 bg-accent/15 text-accent-fg"
    } else {
        "border-edge-input bg-surface-input/80 text-fg-muted hover:text-fg hover:bg-surface-hover"
    };
    let toggle_label = if is_previewing {
        t!("Back to writing markdown")
    } else {
        t!("Preview rendered markdown")
    };
    let is_empty = value.is_empty();
    let preview = value.clone();
    let reset_mentions = mentions.reset;
    rsx! {
        div { class: "rounded border border-edge-input overflow-hidden focus-within:border-accent flex flex-col {class}",
            div {
                class: "relative w-full bg-surface-control flex-1 overflow-hidden",
                class: if compact { "min-h-[120px]" } else { "min-h-[160px]" },
                "data-testid": "description-editor-body",
                textarea {
                    onmounted: move |event| textarea.keep_text_area(&event),
                    "data-testid": test_id,
                    value,
                    oninput: move |event| {
                        follow_field.call(());
                        change.call(event.value());
                    },
                    onpaste: handle_paste,
                    onfocusout: move |_| {
                        reset_mentions.call(());
                        paste_plain.set(false);
                    },
                    onkeydown: handle_key,
                    onclick: move |_| follow_field.call(()),
                    "inert": is_previewing.then_some(INERT),
                    class: "absolute inset-0 w-full h-full bg-transparent pl-3 pr-28 py-2 text-sm text-fg-tertiary focus:outline-none resize-none overflow-y-auto",
                }
                if mentions.menu_open {
                    DescriptionMentionMenu {
                        items: mentions.items,
                        is_loading: mentions.is_loading,
                        active_index: mentions.active_index,
                        helper_text: mentions.helper_text,
                        onselect: mentions.select_item,
                        onhover: mentions.set_active_index,
                    }
                }
                if is_empty && !is_previewing {
                    div { class: "absolute inset-0 pointer-events-none",
                        div { class: "absolute inset-x-0 top-0 pl-3 pr-28 py-2",
                            span { class: "block text-sm text-fg-faint", {placeholder} }
                        }
                        div { class: "absolute inset-0 flex items-center justify-center",
                            span { class: "inline-flex items-center gap-2 rounded-md border border-dashed border-edge px-3 py-1.5 text-xs text-fg-muted",
                                Icon { icon: PAPERCLIP, size: 14.0 }
                                {t!("Paste or drop files here")}
                            }
                        }
                    }
                }
                if is_previewing {
                    div {
                        class: "markdown-on-control absolute inset-0 bg-surface-control pl-3 pr-28 py-2 overflow-y-auto",
                        "data-testid": "description-preview",
                        if is_empty {
                            span { class: "text-sm text-fg-faint", {t!("Nothing to preview")} }
                        } else {
                            MarkdownRenderer { content: preview }
                        }
                    }
                }
                button {
                    r#type: "button",
                    onclick: toggle_preview,
                    class: "absolute top-3 right-3 z-10 inline-flex items-center gap-1.5 rounded border px-2 py-1 text-xs transition active:scale-95 {toggle_look}",
                    "aria-label": toggle_label,
                    "aria-pressed": "{is_previewing}",
                    "data-testid": "description-preview-toggle",
                    if is_previewing {
                        Icon { icon: PEN_LINE, size: 13.0 }
                        {t!("Write")}
                    } else {
                        Icon { icon: EYE, size: 13.0 }
                        {t!("Preview")}
                    }
                }
            }
        }
    }
}
