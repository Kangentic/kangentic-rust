//! The app's own mark.

use dioxus::prelude::*;

use crate::marks::{BRAND_MARK, BRAND_MARK_MONO};

/// The brandmark, as large as its class says. `mono` draws all of it in the text's color.
#[component]
pub fn BrandMark(
    #[props(default)] class: String,
    #[props(default)] mono: bool,
    style: Option<String>,
) -> Element {
    rsx! {
        span {
            class: "inline-block [&>svg]:block [&>svg]:h-full [&>svg]:w-full {class}",
            style,
            "aria-hidden": "true",
            dangerous_inner_html: if mono { BRAND_MARK_MONO } else { BRAND_MARK },
        }
    }
}
