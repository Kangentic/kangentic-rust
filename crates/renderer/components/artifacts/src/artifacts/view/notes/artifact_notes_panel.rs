use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_shared_types::ViewerVersionRef;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::page::{self, WebEvent, use_element_ref};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{ARROW_UP, IMAGE_PLUS, LOADER_CIRCLE, X};
use kangentic_ui_stores_board::open::{ArtifactNoteImage, ArtifactViewNote};
use kangentic_ui_stores_board::screen::{Life, use_effect_on};
use wasm_bindgen::JsCast;
use web_sys::{ClipboardEvent, DataTransfer, DragEvent, File, HtmlTextAreaElement, Node};

use super::artifact_notes_model::image_numbers;
use super::message_image::{drag_holds_image, image_files_in};
use crate::app::use_artifacts_app;
use crate::artifacts::view::floating_pill_classes::FLOAT_EDGE_CLASS;
use crate::messages::ReadSavedImage;

const PREVIEW_WIDTH: f64 = 420.0;
const PREVIEW_HEIGHT: f64 = 320.0;

/// The picture of a note in its tip. The small one stands in until the saved one is read.
#[component]
fn WholeImage(image: ArtifactNoteImage) -> Element {
    let app = use_artifacts_app();
    let mut source = use_signal(|| None::<String>);
    use_effect_on(image.path.clone(), move |path| {
        let life = Life::default();
        let read = app.ask(ReadSavedImage {
            file_path: path.clone(),
        });
        let shown = life.clone();
        drop(app.start(async move {
            // The core has reported a failure, and the small picture stays.
            if let Ok(data_url) = read.await
                && !shown.is_over()
            {
                source.set(data_url);
            }
        }));
        life.end_on_drop()
    });
    let (width, height) = (image.width.get(), image.height.get());
    let scale = (PREVIEW_WIDTH / width)
        .min(PREVIEW_HEIGHT / height)
        .min(1.0);
    let side = |size: f64| js::round(size * scale).max(1.0);
    let whole = source();
    rsx! {
        img {
            src: whole.clone().unwrap_or(image.thumbnail),
            alt: "",
            width: "{side(width)}",
            height: "{side(height)}",
            class: if whole.is_some_and(|whole| !whole.is_empty()) { "block" } else { "block opacity-40" },
            "data-testid": "artifact-note-image-whole",
        }
    }
}

fn transfer_of(event: &Event<DragData>) -> Option<DataTransfer> {
    event.web()?.dyn_into::<DragEvent>().ok()?.data_transfer()
}

/// The message to the agent, with the notes that go with it.
#[component]
pub fn ArtifactNotesPanel(
    artifact_name: String,
    notes: Vec<ArtifactViewNote>,
    /// The version on the canvas. A note of another one names it.
    shown: ViewerVersionRef,
    text: String,
    ontext: EventHandler<String>,
    onimages: EventHandler<Vec<File>>,
    to_design_agent: bool,
    /// The empty field says so. It takes the next message all the same.
    designer_working: bool,
    sending: bool,
    sendable: bool,
    onremove: EventHandler<String>,
    /// Moves the canvas to the mark with this number.
    onglide: EventHandler<usize>,
    onsend: EventHandler<()>,
) -> Element {
    let app = use_artifacts_app();
    let (area, list, panel) = (use_element_ref(), use_element_ref(), use_element_ref());
    let mut image_over = use_signal(|| false);
    let numbers_of_images = image_numbers(&notes);
    use_effect_on(text.clone(), {
        let area = area.clone();
        move |_| {
            let area = area.get()?.dyn_into::<HtmlTextAreaElement>().ok()?;
            app.elsewhere.fit_textarea(&area);
            None::<()>
        }
    });
    let note_count = notes.len();
    use_effect_on(note_count, {
        let list = list.clone();
        move |_| {
            if let Some(list) = list.get() {
                list.set_scroll_top(list.scroll_height());
            }
        }
    });
    let drag_over = move |event: Event<DragData>| {
        let transfer = transfer_of(&event);
        if !drag_holds_image(transfer.as_ref()) {
            return;
        }
        event.prevent_default();
        page::stop(&event);
        if let Some(transfer) = transfer {
            transfer.set_drop_effect("copy");
        }
        image_over.set(true);
    };
    let has_text = !text.is_empty();
    let placeholder = if note_count > 0 {
        t!("Add a message")
    } else if sending {
        t!("Sending")
    } else if to_design_agent && designer_working {
        t!("Designer is working. Send a message")
    } else if to_design_agent {
        t!("Send a message to the Designer")
    } else {
        t!("Send a message to the task's agent")
    };
    let look = if image_over() {
        "border-accent bg-[color-mix(in_srgb,var(--color-accent)_10%,var(--color-surface-raised))]"
    } else {
        "border-transparent bg-surface-raised"
    };
    rsx! {
        div {
            onmounted: {
                let panel = panel.clone();
                move |event| panel.keep(&event)
            },
            ondragenter: drag_over,
            ondragover: drag_over,
            ondragleave: move |event| {
                let leaving = event.web().and_then(|event| event.dyn_into::<DragEvent>().ok());
                let next = leaving.and_then(|event| event.related_target());
                let next = next.and_then(|next| next.dyn_into::<Node>().ok());
                if !panel.contains(next.as_ref()) {
                    image_over.set(false);
                }
            },
            ondrop: move |event| {
                image_over.set(false);
                let files = image_files_in(transfer_of(&event).as_ref());
                if files.is_empty() {
                    return;
                }
                event.prevent_default();
                page::stop(&event);
                onimages.call(files);
            },
            class: "pointer-events-auto min-w-0 rounded-[20px] border {FLOAT_EDGE_CLASS} {look}",
            "data-image-over": image_over().then_some("true"),
            "data-testid": "artifact-notes",
            if note_count > 0 {
                ol {
                    onmounted: move |event| list.keep(&event),
                    class: "max-h-[129px] overflow-y-auto border-b border-edge px-2 py-1 [&::-webkit-scrollbar-track]:mt-3",
                    "aria-label": t!("Notes"),
                    "data-testid": "artifact-notes-list",
                    for (index , note) in notes.into_iter().enumerate() {
                        NoteRow {
                            key: "{note.id}",
                            number: index + 1,
                            image_number: numbers_of_images.get(&note.id).copied(),
                            other_version: note.version != shown,
                            note,
                            onremove,
                            onglide,
                        }
                    }
                }
            }
            div { class: "relative flex items-end gap-1.5 py-[5px] pl-3.5 pr-[5px]",
                if image_over() {
                    span {
                        class: "pointer-events-none absolute left-3.5 top-[8px] flex items-center gap-1.5 text-xs leading-5 text-accent-fg",
                        "data-testid": "artifact-notes-drop-hint",
                        Icon { icon: IMAGE_PLUS, size: 14.0 }
                        {t!("Drop to add it as a note")}
                    }
                }
                textarea {
                    onmounted: move |event| area.keep_text_area(&event),
                    rows: "1",
                    value: text,
                    oninput: move |event| ontext.call(event.value()),
                    onkeydown: move |event: KeyboardEvent| {
                        if event.is_composing() {
                            return;
                        }
                        if event.key() == Key::Escape && has_text {
                            page::stop(&event);
                            ontext.call(String::new());
                            return;
                        }
                        if event.key() != Key::Enter || event.modifiers().shift() {
                            return;
                        }
                        event.prevent_default();
                        if !event.is_auto_repeating() {
                            onsend.call(());
                        }
                    },
                    onpaste: move |event| {
                        let pasted = event.web().and_then(|event| event.dyn_into::<ClipboardEvent>().ok());
                        let transfer = pasted.and_then(|event| event.clipboard_data());
                        let files = image_files_in(transfer.as_ref());
                        let has_text = transfer
                            .and_then(|transfer| transfer.get_data("text/plain").ok())
                            .is_some_and(|text| !text.is_empty());
                        if files.is_empty() || has_text {
                            return;
                        }
                        event.prevent_default();
                        page::stop(&event);
                        onimages.call(files);
                    },
                    placeholder,
                    "aria-label": t!("Message about {artifactName}", artifactName = artifact_name),
                    "data-testid": "artifact-notes-input",
                    class: if image_over() { "max-h-[160px] min-w-0 flex-1 resize-none bg-transparent py-[3px] text-xs leading-5 text-fg placeholder:text-fg-faint outline-none invisible" } else { "max-h-[160px] min-w-0 flex-1 resize-none bg-transparent py-[3px] text-xs leading-5 text-fg placeholder:text-fg-faint outline-none" },
                }
                Tooltip {
                    label: t!("Send all"),
                    draw: move |tip: Vec<Attribute>| rsx! {
                        button {
                            r#type: "button",
                            onclick: move |_| onsend.call(()),
                            disabled: !sendable,
                            "aria-label": t!("Send notes to the agent"),
                            "data-testid": "artifact-notes-send",
                            class: if sendable { "flex h-7 w-7 flex-shrink-0 items-center justify-center rounded-full transition-colors bg-accent-emphasis text-accent-on hover:bg-accent" } else { "flex h-7 w-7 flex-shrink-0 items-center justify-center rounded-full transition-colors bg-surface-hover text-fg-faint" },
                            ..tip,
                            if sending && !sendable {
                                Icon { icon: LOADER_CIRCLE, size: 14.0, class: "animate-spin", "data-testid": "artifact-notes-sending" }
                            } else {
                                Icon { icon: ARROW_UP, size: 15.0 }
                            }
                        }
                    },
                }
            }
        }
    }
}

#[component]
fn NoteRow(
    number: usize,
    /// Which of the images it is, for a note that is one.
    image_number: Option<usize>,
    other_version: bool,
    note: ArtifactViewNote,
    onremove: EventHandler<String>,
    onglide: EventHandler<usize>,
) -> Element {
    let glides = note.mark.is_some() && !other_version;
    let version_label = match &note.version {
        ViewerVersionRef::Original(_) => t!("Original"),
        ViewerVersionRef::Number(version) => format!("v{version}"),
    };
    let remove_label = t!("Remove note {number}", number = number.to_string());
    let image_label = t!(
        "Image {imageNumber}",
        imageNumber = image_number.unwrap_or_default().to_string()
    );
    let (id, text) = (note.id, note.text);
    rsx! {
        li { class: "flex h-[30px] items-center gap-2 rounded px-1", "data-testid": "artifact-note",
            button {
                r#type: "button",
                onclick: move |_| {
                    if glides {
                        onglide.call(number);
                    }
                },
                class: if glides { "flex min-w-0 flex-1 items-center gap-2 rounded text-left hover:bg-surface-hover/50" } else { "flex min-w-0 flex-1 items-center gap-2 rounded text-left cursor-default" },
                "data-testid": "artifact-note-glide",
                span {
                    class: if note.mark.is_some() { "flex h-[18px] w-[18px] flex-shrink-0 items-center justify-center rounded-full text-[11px] font-bold bg-accent-emphasis text-accent-on" } else { "flex h-[18px] w-[18px] flex-shrink-0 items-center justify-center rounded-full text-[11px] font-bold bg-surface-hover text-fg-muted" },
                    "aria-hidden": "true",
                    "{number}"
                }
                if let Some(image) = note.image {
                    Tooltip {
                        label: image_label.clone(),
                        describe: false,
                        content: rsx! {
                            WholeImage { image: image.clone() }
                        },
                        draw: move |tip: Vec<Attribute>| rsx! {
                            span { class: "flex min-w-0 items-center gap-2", "data-testid": "artifact-note-image", ..tip,
                                img {
                                    src: image.thumbnail.clone(),
                                    alt: "",
                                    draggable: "false",
                                    class: "h-[22px] w-[22px] flex-shrink-0 rounded-[3px] border border-edge-input object-cover object-left-top",
                                }
                                span { class: "min-w-0 truncate text-xs text-fg", {image_label.clone()} }
                            }
                        },
                    }
                } else {
                    Tooltip {
                        label: text.clone(),
                        draw: move |tip: Vec<Attribute>| rsx! {
                            span { class: "min-w-0 truncate text-xs text-fg", ..tip, {text.clone()} }
                        },
                    }
                }
                if other_version {
                    span { class: "flex-shrink-0 rounded border border-edge px-1 text-[11px] text-fg-muted", {version_label} }
                }
            }
            Tooltip {
                label: t!("Remove note"),
                draw: move |tip: Vec<Attribute>| {
                    let id = id.clone();
                    rsx! {
                        button {
                            r#type: "button",
                            onclick: move |_| onremove.call(id.clone()),
                            "aria-label": remove_label.clone(),
                            class: "rounded p-1 text-fg-faint transition-colors hover:bg-surface-hover hover:text-fg-tertiary",
                            "data-testid": "artifact-note-remove",
                            ..tip,
                            Icon { icon: X, size: 12.0 }
                        }
                    }
                },
            }
        }
    }
}
