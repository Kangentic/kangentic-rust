//! The small bar over the page: Mark, Undo, and a grip that moves it to another corner.
//!
//! The corner is kept for each project in the storage of the page.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::page::{ElementRef, WebEvent, use_element_ref};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{GRIP_VERTICAL, HIGHLIGHTER, UNDO_2};
use kangentic_ui_utils_text::look::tooltip::tip_label;
use serde::{Deserialize, Serialize};

use crate::page_parts::{client_point, local_storage};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AnnotationBarCorner {
    #[default]
    TopRight,
    TopLeft,
    BottomRight,
    BottomLeft,
}

impl AnnotationBarCorner {
    const ALL: [Self; 4] = [
        Self::TopRight,
        Self::TopLeft,
        Self::BottomRight,
        Self::BottomLeft,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TopRight => "top-right",
            Self::TopLeft => "top-left",
            Self::BottomRight => "bottom-right",
            Self::BottomLeft => "bottom-left",
        }
    }

    const fn class(self) -> &'static str {
        match self {
            Self::TopRight => "top-2 right-2",
            Self::TopLeft => "top-2 left-2",
            Self::BottomRight => "bottom-2 right-2",
            Self::BottomLeft => "bottom-2 left-2",
        }
    }
}

fn storage_key(project_id: Option<&str>) -> String {
    format!("kng-annotation-bar-corner:{}", project_id.unwrap_or("none"))
}

/// Where the bar was in this project. The top right corner when nothing says so.
#[must_use]
pub fn read_bar_corner(project_id: Option<&str>) -> AnnotationBarCorner {
    let kept =
        local_storage().and_then(|storage| storage.get_item(&storage_key(project_id)).ok()?);
    let is_kept = |corner: &AnnotationBarCorner| kept.as_deref() == Some(corner.as_str());
    AnnotationBarCorner::ALL
        .into_iter()
        .find(is_kept)
        .unwrap_or_default()
}

/// Without a storage the corner is not kept, and the bar still moves for now.
pub fn write_bar_corner(project_id: Option<&str>, corner: AnnotationBarCorner) {
    if let Some(storage) = local_storage() {
        // A blocked storage only forgets the corner.
        let _ = storage.set_item(&storage_key(project_id), corner.as_str());
    }
}

/// The corner nearest a point inside a box.
#[must_use]
pub fn nearest_corner(x: f64, y: f64, width: f64, height: f64) -> AnnotationBarCorner {
    match (y < height / 2.0, x < width / 2.0) {
        (true, true) => AnnotationBarCorner::TopLeft,
        (true, false) => AnnotationBarCorner::TopRight,
        (false, true) => AnnotationBarCorner::BottomLeft,
        (false, false) => AnnotationBarCorner::BottomRight,
    }
}

/// How far the grip was dragged, and from where.
#[derive(Clone, Copy, PartialEq)]
struct Drag {
    from: (f64, f64),
    by: (f64, f64),
}

fn place_of(event: &PointerEvent) -> (f64, f64) {
    let place = event.web().and_then(|event| client_point(&event));
    place.unwrap_or_else(|| {
        let place = event.client_coordinates();
        (place.x, place.y)
    })
}

#[component]
pub fn AnnotationBar(
    /// Where the pane finds the bar.
    bar: ElementRef,
    corner: AnnotationBarCorner,
    oncornerchange: EventHandler<AnnotationBarCorner>,
    mark_active: bool,
    can_undo: bool,
    /// A stroke is being drawn, and the bar never hides the ink.
    faded: bool,
    ontogglemark: EventHandler<()>,
    onundo: EventHandler<()>,
) -> Element {
    let mut drag = use_signal(|| None::<Drag>);
    let grip = use_element_ref();
    let press = {
        let grip = grip.clone();
        move |event: PointerEvent| {
            event.prevent_default();
            // Fails only for a pointer that is up again. The original throws then, before the drag starts.
            if grip
                .get()
                .is_some_and(|grip| grip.set_pointer_capture(event.pointer_id()).is_err())
            {
                return;
            }
            drag.set(Some(Drag {
                from: place_of(&event),
                by: (0.0, 0.0),
            }));
        }
    };
    let follow = move |event: PointerEvent| {
        let pressed = *drag.peek();
        if let Some(Drag { from, .. }) = pressed {
            let (x, y) = place_of(&event);
            let by = (x - from.0, y - from.1);
            drag.set(Some(Drag { from, by }));
        }
    };
    let release = use_callback({
        let grip = grip.clone();
        move |event: PointerEvent| {
            let was_pressed = drag.peek().is_some();
            drag.set(None);
            if !was_pressed {
                return;
            }
            let container = grip
                .get()
                .and_then(|grip| grip.closest("[data-annotation-bar-bounds]").ok().flatten());
            let Some(container) = container else {
                return;
            };
            let bounds = container.get_bounding_client_rect();
            let (x, y) = place_of(&event);
            let (x, y) = (x - bounds.left(), y - bounds.top());
            let next = nearest_corner(x, y, bounds.width(), bounds.height());
            if next != corner {
                oncornerchange.call(next);
            }
        }
    });
    let button_class = |is_active: bool| {
        let look = if is_active {
            "bg-accent/20 text-accent-fg"
        } else {
            "text-fg-muted hover:text-fg hover:bg-surface-hover"
        };
        format!("flex items-center justify-center w-7 h-7 rounded transition-colors {look}")
    };
    let mark_class = button_class(mark_active);
    let undo_class = format!(
        "{} disabled:opacity-40 disabled:hover:bg-transparent",
        button_class(false)
    );
    let corner_class = corner.class();
    let fade_class = if faded { "opacity-30" } else { "opacity-100" };
    let moved = drag().map(|Drag { by: (x, y), .. }| format!("translate({x}px, {y}px)"));
    let undo_tip = tip_label(
        !can_undo,
        Some(&t!("Nothing marked yet")),
        Some(&t!("Undo the last mark")),
    )
    .to_owned();
    rsx! {
        div {
            onmounted: move |event| bar.keep(&event),
            class: "absolute {corner_class} z-10 flex items-center gap-0.5 p-[3px] rounded-lg border border-edge bg-surface shadow-lg transition-opacity duration-150 {fade_class}",
            transform: moved,
            // A press on the bar leaves the keyboard in the note that is being written.
            onmousedown: move |event| event.prevent_default(),
            "data-testid": "annotation-bar",
            "data-corner": corner.as_str(),
            button {
                onmounted: move |event| grip.keep(&event),
                r#type: "button",
                onpointerdown: press,
                onpointermove: follow,
                onpointerup: move |event| release.call(event),
                onpointercancel: move |event| release.call(event),
                class: "flex items-center justify-center w-4 h-7 text-fg-faint hover:text-fg-muted cursor-grab touch-none",
                "aria-label": t!("Move the annotation bar"),
                "data-no-dismiss": "true",
                "data-testid": "annotation-bar-grip",
                Icon { icon: GRIP_VERTICAL, size: 13.0 }
            }
            Tooltip {
                label: t!("Click an element or drag to draw"),
                keys: "browser.inspect",
                draw: move |tip: Vec<Attribute>| rsx! {
                    button {
                        r#type: "button",
                        onclick: move |_| ontogglemark.call(()),
                        class: mark_class.clone(),
                        "aria-label": t!("Mark", context: "Browser pane tool that picks elements and draws on the page"),
                        "aria-pressed": "{mark_active}",
                        "data-testid": "browser-inspect-toggle",
                        ..tip,
                        Icon { icon: HIGHLIGHTER, size: 15.0 }
                    }
                },
            }
            Tooltip {
                label: undo_tip,
                keys: can_undo.then(|| "browser.undoMark".to_owned()),
                draw: move |tip: Vec<Attribute>| rsx! {
                    button {
                        r#type: "button",
                        onclick: move |_| onundo.call(()),
                        disabled: !can_undo,
                        class: undo_class.clone(),
                        "aria-label": t!("Undo"),
                        "data-testid": "annotation-undo",
                        ..tip,
                        Icon { icon: UNDO_2, size: 15.0 }
                    }
                },
            }
        }
    }
}
