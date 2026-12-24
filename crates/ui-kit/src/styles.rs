//! The app's look.

use dioxus::prelude::*;

/// Puts the stylesheet on the page. The root of the app and [`Pages`](crate::pages::Pages) have it, so a
/// screen does not.
#[component]
pub fn Styles() -> Element {
    // `dx` would rewrite the colors, and round them on the way.
    let href = asset!("/styles/built.css", AssetOptions::css().with_minify(false));
    rsx! {
        document::Stylesheet { href }
    }
}
