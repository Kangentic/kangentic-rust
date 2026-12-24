//! An attached picture over the whole page: `ImagePreviewOverlay.tsx`.

use dioxus::prelude::*;
use kangentic_ui_common::page;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::X;

/// A click anywhere but on the picture closes it. As in the original, one on the button calls `onclose` twice.
#[component]
pub fn ImagePreviewOverlay(url: String, filename: String, onclose: EventHandler<()>) -> Element {
    rsx! {
        div {
            class: "fixed inset-0 bg-black/80 flex flex-col items-center justify-center z-[60] overlay-backdrop-in",
            onclick: move |_| onclose.call(()),
            button {
                class: "absolute top-4 right-4 p-2 text-fg-muted hover:text-fg-secondary transition-colors",
                onclick: move |_| onclose.call(()),
                Icon { icon: X, size: 24.0 }
            }
            img {
                src: url,
                alt: filename.clone(),
                class: "max-w-[90vw] max-h-[85vh] object-contain",
                onclick: move |event| page::stop(&event),
            }
            p { class: "mt-2 text-sm text-fg-muted", {filename.clone()} }
        }
    }
}
