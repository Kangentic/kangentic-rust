//! A column's icon or dot in its color, as the rail, the overview and the head of a column draw it.

use dioxus::prelude::*;
use kangentic_ui_common::marks::swimlane_icons::{ColumnIcon, RegistryIcon, use_registry_icon};
use kangentic_ui_utils_text::look::swimlane_icons::{COLUMN_ICON_STROKE_WIDTH, role_icon_name};

/// The color as a style takes it. It comes from settings a team shares. One with a second property in it is no
/// color, and React draws none that is `!important`.
pub fn one_color(color: &str) -> &str {
    if color.contains([';', '!']) {
        ""
    } else {
        color
    }
}

/// The icon of the column, else that of its role, else a dot.
#[component]
pub fn ColumnMark(
    column: ColumnIcon,
    color: String,
    size: f64,
    /// Of the dot.
    dot_class: &'static str,
    /// An icon of its own that is not known shows the dot, not the icon of the role.
    #[props(default)]
    shows_unknown: bool,
) -> Element {
    let is_known = use_registry_icon(column.icon.as_deref()).is_some();
    let own = column.icon.filter(|icon| !icon.is_empty());
    let hides_role = shows_unknown && own.is_some();
    let role = column.role.and_then(|role| role.known());
    let role = role
        .filter(|_| !hides_role)
        .map(|role| role_icon_name(role).to_owned());
    let name = own.filter(|_| is_known).or(role);
    let color = one_color(&color);
    match name {
        Some(name) => rsx! {
            RegistryIcon {
                name,
                size,
                stroke_width: COLUMN_ICON_STROKE_WIDTH,
                style: "color:{color}",
                class: "flex-shrink-0",
            }
        },
        None => rsx! {
            span { class: dot_class, style: "background-color:{color}" }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::one_color;

    /// A browser takes the text as one value of `style.color`, which these two are not.
    #[test]
    fn a_color_is_one_value() {
        assert_eq!(one_color("#ff0000"), "#ff0000");
        assert_eq!(one_color("rgb(1 2 3 / 50%)"), "rgb(1 2 3 / 50%)");
        assert_eq!(one_color("#ff0000; display: none"), "");
        assert_eq!(one_color("#ff0000 !important"), "");
    }
}
