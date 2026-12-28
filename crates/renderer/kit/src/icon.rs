//! The lucide icons, drawn as `lucide-react` draws them.

use std::borrow::Cow;

use dioxus::prelude::*;

/// Every icon the original's screens import by name.
#[rustfmt::skip]
mod data;

pub use data::*;

/// One icon's shapes, on a 24 by 24 field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IconData {
    /// `lucide-layers lucide-layers-3`: its name, then its older ones.
    classes: Cow<'static, str>,
    shapes: Cow<'static, str>,
}

impl IconData {
    pub(crate) const fn new(classes: &'static str, shapes: &'static str) -> Self {
        Self {
            classes: Cow::Borrowed(classes),
            shapes: Cow::Borrowed(shapes),
        }
    }

    /// An icon that is chosen by name while the app runs. `shapes` is SVG and goes into the page as it
    /// is, so it only ever comes from the app's own catalog.
    #[must_use]
    pub fn from_catalog(classes: String, shapes: String) -> Self {
        Self {
            classes: Cow::Owned(classes),
            shapes: Cow::Owned(shapes),
        }
    }
}

/// An icon in the text's color. A screen reader skips it unless it is given a `label`, a `title`, a `role` or
/// any `aria` attribute.
#[component]
pub fn Icon(
    icon: IconData,
    #[props(default = 24.0)] size: f64,
    #[props(default = 2.0)] stroke_width: f64,
    #[props(default)] class: String,
    /// What it says to a screen reader.
    label: Option<String>,
    #[props(default = "none".to_owned())] fill: String,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> Element {
    let is_told = |name: &str| name.starts_with("aria-") || name == "role" || name == "title";
    let is_told = label.is_some() || attributes.iter().any(|attribute| is_told(attribute.name));
    rsx! {
        svg {
            xmlns: "http://www.w3.org/2000/svg",
            width: "{size}",
            height: "{size}",
            view_box: "0 0 24 24",
            fill,
            stroke: "currentColor",
            stroke_width: "{stroke_width}",
            stroke_linecap: "round",
            stroke_linejoin: "round",
            class: "{classes(&icon.classes, &class)}",
            "aria-hidden": if !is_told { "true" },
            "aria-label": label,
            dangerous_inner_html: "{icon.shapes}",
            ..attributes,
        }
    }
}

/// Each class once, in the order they come.
fn classes(own: &str, given: &str) -> String {
    let mut seen: Vec<&str> = vec!["lucide"];
    for class in own.split_whitespace().chain(given.split_whitespace()) {
        if !seen.contains(&class) {
            seen.push(class);
        }
    }
    seen.join(" ")
}
