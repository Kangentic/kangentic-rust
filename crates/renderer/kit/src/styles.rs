//! The app's look.
//!
//! Tailwind writes a value of the original's theme out only where a file it reads names it. For the original it reads the
//! tests too, so 0.74.0 as it ships also has `--color-amber-200`, `--color-green-100`, `--font-weight-light`,
//! `--color-fg-tertiary`, `--color-accent-emphasis`, `--color-accent-on`, `--color-tooltip-chip`,
//! `--color-tooltip-muted` and `--color-tooltip-rich-muted`. Here these lines name them.

use dioxus::prelude::*;

/// Puts the stylesheet on the page. The root of the app and [`Pages`](crate::pages::Pages) have it, so a
/// screen does not.
#[component]
pub fn Styles() -> Element {
    // `dx` would rewrite the colors, and round them on the way.
    // In the page's head from the start, or the first screen shows for a moment without a look.
    let sheet = asset!(
        "/styles/built.css",
        AssetOptions::css()
            .with_minify(false)
            .with_static_head(true)
    );
    // Only named here, so that `dx` finds it and writes its link into the head. A `document::Stylesheet` would add the
    // same file once more, and the browser would then compare every element with all rules twice.
    std::hint::black_box(sheet);
    VNode::empty()
}
