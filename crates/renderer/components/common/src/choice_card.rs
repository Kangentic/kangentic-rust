use dioxus::prelude::*;

use crate::controls::segmented_control::{SegmentedControl, SegmentedControlOption};
use crate::fields::setting_text::SettingText;
use crate::outside::use_outside;
use crate::toggle_card::TOGGLE_CARD_SURFACE;

/// A setting with a few short choices beside its name.
#[component]
pub fn ChoiceCard<Value: Clone + PartialEq + 'static>(
    #[props(into)] label: String,
    #[props(into)] description: String,
    info: Option<String>,
    options: Vec<SegmentedControlOption<Value>>,
    value: Value,
    onchange: EventHandler<Value>,
    test_id: Option<String>,
) -> Element {
    let outside = use_outside();
    let info = info.filter(|info| !info.is_empty());
    let label_trailing = info.map(|info| outside.info_tip(&label, &info));
    rsx! {
        div { class: "flex w-full items-center justify-between gap-3 rounded-md border px-3.5 py-2.5 {TOGGLE_CARD_SURFACE.disabled}",
            SettingText { class: "flex-1", label: label.clone(), description, label_trailing }
            SegmentedControl {
                options,
                value,
                onchange,
                quiet: true,
                aria_label: label,
                test_id,
                class: "flex-shrink-0",
            }
        }
    }
}
