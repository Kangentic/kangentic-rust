use dioxus::prelude::*;
use kangentic_shared_types::PopOutDescriptor;

use super::pop_out_button::PopOutButton;

/// The header of something that can move to a window of its own, with the button for that at its end.
#[component]
pub fn DetachableSurfaceHeader(
    descriptor: PopOutDescriptor,
    children: Element,
    /// Buttons before the last one.
    actions: Option<Element>,
    #[props(default)] pop_out_labeled: bool,
    #[props(default = "px-3 py-1.5".to_owned())] class: String,
) -> Element {
    let kind = descriptor.kind().as_str();
    rsx! {
        div {
            class: "flex items-center gap-2 border-b border-edge flex-shrink-0 {class}",
            "data-testid": "surface-header-{kind}",
            div { class: "flex items-center gap-1.5 min-w-0 flex-1", {children} }
            {actions}
            PopOutButton { descriptor, labeled: pop_out_labeled }
        }
    }
}
