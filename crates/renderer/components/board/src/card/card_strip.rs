//! The strip on top of a card.

use dioxus::prelude::*;
use kangentic_shared_types::{AppConfigCardDensity, OrUnknown};

/// How dense the cards are: `AppConfig['cardDensity']`.
pub type CardDensity = OrUnknown<AppConfigCardDensity>;

#[component]
pub fn CardStrip(
    #[props(default)] class: String,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    rsx! {
        div {
            class: "h-[29px] px-2.5 flex items-center justify-between gap-2 border-b border-edge bg-surface/30 shrink-0 {class}",
            ..attributes,
            {children}
        }
    }
}

/// Takes the strip to the edges of its card, past the padding.
#[must_use]
pub fn card_strip_bleed_class(density: &CardDensity) -> &'static str {
    if density.known() == Some(AppConfigCardDensity::Comfortable) {
        "-mx-3 -mt-3 mb-2 rounded-t-[5px] overflow-hidden"
    } else {
        "-mx-2.5 -mt-2.5 mb-2 rounded-t-[5px] overflow-hidden"
    }
}
