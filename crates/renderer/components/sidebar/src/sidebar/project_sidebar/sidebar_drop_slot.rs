use dioxus::prelude::*;

use super::sidebar_row::project_row_indent;

/// The empty row where a project from another group would land.
#[component]
pub fn SidebarDropSlot(project_name: String, height_px: f64, is_grouped: bool) -> Element {
    let indent = project_row_indent(is_grouped);
    rsx! {
        div {
            "aria-hidden": "true",
            "data-testid": "sidebar-drop-slot",
            height: "{height_px}px",
            opacity: "0.4",
            class: "mx-1 box-border flex items-center rounded-md pr-1 text-sm text-fg-muted {indent}",
            span { class: "truncate font-medium min-w-0 select-none", {project_name} }
        }
    }
}
