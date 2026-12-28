use dioxus::prelude::*;
use kangentic_i18n::t;

/// How many characters a description has too many.
#[component]
pub fn DescriptionLimitNote(overage: i64) -> Element {
    if overage <= 0 {
        return VNode::empty();
    }
    let text = t!(
        "{overage, plural, one {# character over the limit} other {# characters over the limit}}",
        overage = overage
    );
    rsx! {
        p { class: "text-xs text-danger", "data-testid": "task-description-over-limit", {text} }
    }
}
