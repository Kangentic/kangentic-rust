//! A box of one size for an icon that changes.

use dioxus::prelude::*;

/// Keeps the click on itself while the icon in it is swapped for another between the press and the release.
/// `grow` lets it get wider than `size`.
#[component]
pub fn IconSlot(
    size: f64,
    #[props(default)] class: String,
    #[props(default)] grow: bool,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    rsx! {
        span {
            class: "grid place-items-center [&>*]:pointer-events-none {class}",
            style: if grow { "min-width:{size}px;height:{size}px" } else { "width:{size}px;height:{size}px" },
            ..attributes,
            {children}
        }
    }
}
