//! What a base names: `BaseKindIcon.tsx`.

use dioxus::prelude::*;
use kangentic_shared_types::GitResolveRefResultOkKind;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{GIT_BRANCH, GIT_COMMIT_HORIZONTAL, MILESTONE};

/// A branch has an icon only with `show_branch`.
#[component]
pub fn BaseKindIcon(
    kind: GitResolveRefResultOkKind,
    #[props(default = 10.0)] size: f64,
    #[props(default)] show_branch: bool,
) -> Element {
    let icon = match kind {
        GitResolveRefResultOkKind::Tag => MILESTONE,
        GitResolveRefResultOkKind::Commit => GIT_COMMIT_HORIZONTAL,
        GitResolveRefResultOkKind::Branch if show_branch => GIT_BRANCH,
        GitResolveRefResultOkKind::Branch => return rsx! {},
    };
    rsx! {
        Icon { icon, size, class: "shrink-0" }
    }
}
