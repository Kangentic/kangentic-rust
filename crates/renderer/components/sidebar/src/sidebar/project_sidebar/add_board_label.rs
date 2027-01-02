use dioxus::prelude::*;
use kangentic_i18n::t;

use crate::rich_text::with_tag;

/// The text of Add board in the two menus that add something. It names the project the board goes to
/// (`AddBoardLabel.tsx` of 0.77.0).
#[component]
pub fn AddBoardLabel(project_name: Option<String>) -> Element {
    match project_name {
        None => rsx! { {t!("Add board")} },
        Some(name) => with_tag(
            &t!("Add board to <0>{projectName}</0>", projectName = name),
            |inside| rsx! { span { class: "font-semibold text-fg", {inside} } },
        ),
    }
}
