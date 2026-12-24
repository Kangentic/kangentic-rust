use dioxus::prelude::*;

/// A version, or another word for what an artifact is, on a quiet ground.
#[component]
pub fn VersionTag(test_id: Option<String>, children: Element) -> Element {
    rsx! {
        span { class: "flex-shrink-0 rounded bg-fg/[0.07] px-1 text-[11px] text-fg-muted", "data-testid": test_id, {children} }
    }
}
