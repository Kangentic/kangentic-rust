use dioxus::prelude::*;

/// The empty row where a project from another group would land.
#[component]
pub fn SidebarDropSlot(project_name: String, height_px: f64, is_grouped: bool) -> Element {
    let indent = if is_grouped { "pl-6" } else { "pl-2" };
    rsx! {
        div {
            "aria-hidden": "true",
            "data-testid": "sidebar-drop-slot",
            height: "{height_px}px",
            opacity: "0.4",
            class: "mx-1.5 box-border flex items-center rounded-md pr-1.5 text-sm text-fg-muted {indent}",
            span { class: "truncate font-medium min-w-0 select-none", {project_name} }
        }
    }
}
