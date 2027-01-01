use dioxus::prelude::*;
use kangentic_i18n::t;

use crate::badges::pill::{Pill, PillSize};

/// Stands beside the label of a field that may stay empty.
#[component]
pub fn OptionalTag() -> Element {
    rsx! {
        Pill { size: PillSize::Xs, class: "bg-surface-hover text-fg-faint border border-edge/50 font-normal", {t!("Optional")} }
    }
}
