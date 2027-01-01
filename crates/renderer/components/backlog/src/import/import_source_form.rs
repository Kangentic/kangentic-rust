//! The fields of a source, to add one or to change one.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::badges::optional_tag::OptionalTag;
use kangentic_ui_common::page::{self, ElementRef, use_element_ref};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{INFO, LOADER_CIRCLE};

use crate::import::import_providers::{Provider, SourceTypeOption, get_source_form_title};
use crate::import::import_submenu::{ImportSubmenuBack, ImportSubmenuHeader};

const FIELD_CLASS: &str = "w-full bg-surface/50 border border-edge/50 rounded text-sm text-fg placeholder-fg-muted px-2.5 py-1.5 outline-none focus:border-edge-input";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceFormMode {
    Add,
    Edit,
}

#[component]
fn FieldInfo(about: String, tip: String, test_id: &'static str) -> Element {
    rsx! {
        Tooltip {
            label: tip,
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    "data-testid": test_id,
                    "aria-label": t!("About {about}", about = &about),
                    class: "flex shrink-0 rounded text-fg-faint hover:text-fg-tertiary focus:outline-none focus-visible:ring-1 focus-visible:ring-accent cursor-help",
                    ..tip,
                    Icon { icon: INFO, size: 12.0 }
                }
            },
        }
    }
}

#[component]
pub fn ImportSourceForm(
    provider: &'static Provider,
    source_type: &'static SourceTypeOption,
    mode: SourceFormMode,
    value: String,
    /// Without it the link shows, and nobody can change it.
    onvaluechange: Option<EventHandler<String>>,
    source_name: String,
    onsourcenamechange: EventHandler<String>,
    task_label: String,
    ontasklabelchange: EventHandler<String>,
    busy: bool,
    error: Option<String>,
    onsubmit: EventHandler<()>,
    onback: EventHandler<()>,
    /// Keeps the field for the link.
    value_input: Option<ElementRef>,
) -> Element {
    let own_input = use_element_ref();
    let value_input = value_input.unwrap_or(own_input);
    let field_label = source_type.field_label.map_or_else(
        || t!("URL", context: "import source field"),
        |field_label| field_label.show(),
    );
    let field_tip = source_type.hint.map(|hint| hint.show()).unwrap_or_default();
    let label_field_name = t!("Label", context: "import source field");
    let name_field_name = t!("Name", context: "import source field");
    let label_tip = if source_type.folder_dialog_title.is_some() {
        t!("From the folder name. Put on every task it imports.")
    } else if source_type.named {
        t!("Put on every task it imports.")
    } else {
        t!("From the link. Put on every task it imports.")
    };
    let is_adding = mode == SourceFormMode::Add;
    let onvaluechange = onvaluechange.filter(|_| is_adding);
    let submit_label = if is_adding {
        t!("Connect")
    } else {
        t!("Save", context: "button")
    };
    let is_blank = |text: &str| js::trim(text).is_empty();
    let submit_disabled =
        busy || (is_adding && is_blank(&value)) || (source_type.named && is_blank(&source_name));
    let submit_on_enter = move |event: KeyboardEvent| {
        if event.key() == Key::Enter && !submit_disabled {
            onsubmit.call(());
        }
    };
    let row_class = if source_type.multiline {
        "flex gap-1.5 mb-2 items-start"
    } else {
        "flex gap-1.5 mb-2 items-center"
    };
    let test_id = if is_adding {
        "import-source-connect-btn"
    } else {
        "import-source-save-btn"
    };
    rsx! {
        div { "data-testid": "import-source-form",
            ImportSubmenuHeader {
                icon: provider.icon.draw(),
                heading: get_source_form_title(provider, source_type),
            }
            div { class: "px-3 pt-1 pb-2.5",
                if source_type.named {
                    div { class: "flex items-center gap-1.5 mb-1",
                        span { class: "text-xs text-fg-muted", {name_field_name.clone()} }
                    }
                    input {
                        r#type: "text",
                        onmounted: move |event| {
                            if let Some(input) = page::mounted(&event).filter(|_| is_adding) {
                                page::focus(&input);
                            }
                        },
                        value: source_name,
                        oninput: move |event| onsourcenamechange.call(event.value()),
                        onkeydown: submit_on_enter,
                        maxlength: "100",
                        "aria-label": name_field_name,
                        class: "{FIELD_CLASS} mb-2",
                        "data-testid": "import-source-name-input",
                    }
                }

                div { class: "flex items-center gap-1.5 mb-1",
                    span { class: "text-xs text-fg-muted", {field_label.clone()} }
                    if !field_tip.is_empty() {
                        FieldInfo { about: field_label, tip: field_tip, test_id: "import-source-field-info" }
                    }
                }
                div { class: row_class,
                    if let Some(onvaluechange) = onvaluechange {
                        if source_type.multiline {
                            textarea {
                                onmounted: move |event| value_input.keep_text_area(&event),
                                value,
                                oninput: move |event| onvaluechange.call(event.value()),
                                placeholder: source_type.placeholder,
                                rows: "4",
                                spellcheck: "false",
                                class: "{FIELD_CLASS} min-h-[5.5rem] resize-y",
                                "data-testid": "import-source-url-input",
                            }
                        } else {
                            input {
                                onmounted: move |event| value_input.keep(&event),
                                r#type: "text",
                                value,
                                oninput: move |event| onvaluechange.call(event.value()),
                                onkeydown: move |event| {
                                    if event.key() == Key::Enter {
                                        onsubmit.call(());
                                    }
                                },
                                placeholder: source_type.placeholder,
                                class: FIELD_CLASS,
                                "data-testid": "import-source-url-input",
                            }
                        }
                    } else if source_type.multiline {
                        span {
                            class: "w-full min-w-0 whitespace-pre-wrap break-words bg-surface/30 border border-edge/40 rounded text-sm text-fg-muted px-2.5 py-1.5",
                            "data-testid": "import-source-url-readonly",
                            {value}
                        }
                    } else {
                        Tooltip {
                            label: value.clone(),
                            draw: move |tip: Vec<Attribute>| rsx! {
                                span {
                                    class: "w-full min-w-0 truncate bg-surface/30 border border-edge/40 rounded text-sm text-fg-muted px-2.5 py-1.5",
                                    "data-testid": "import-source-url-readonly",
                                    ..tip,
                                    {value.clone()}
                                }
                            },
                        }
                    }
                }

                div { class: "flex items-center gap-1.5 mb-1",
                    span { class: "text-xs text-fg-muted", {label_field_name.clone()} }
                    OptionalTag {}
                    FieldInfo { about: label_field_name, tip: label_tip, test_id: "import-source-label-info" }
                }
                input {
                    r#type: "text",
                    value: task_label,
                    oninput: move |event| ontasklabelchange.call(event.value()),
                    onkeydown: submit_on_enter,
                    class: "{FIELD_CLASS} mb-2",
                    "data-testid": "import-source-label-input",
                }

                if let Some(error) = error.filter(|error| !error.is_empty()) {
                    p { class: "text-xs text-danger mb-2 break-words", "data-testid": "import-source-error", {error} }
                }
                button {
                    r#type: "button",
                    onclick: move |_| onsubmit.call(()),
                    disabled: submit_disabled,
                    class: "w-full flex items-center justify-center gap-1.5 px-3 py-1.5 text-xs font-medium bg-accent-emphasis hover:bg-accent text-accent-on rounded transition-colors disabled:opacity-50",
                    "data-testid": test_id,
                    if busy {
                        Icon { icon: LOADER_CIRCLE, size: 14.0, class: "animate-spin" }
                    }
                    {submit_label}
                }
            }
            ImportSubmenuBack { onback }
        }
    }
}
