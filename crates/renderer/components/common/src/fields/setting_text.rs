use dioxus::prelude::*;

pub const SETTING_LABEL_CLASS: &str = "text-sm font-medium text-fg";
pub const SETTING_DESCRIPTION_CLASS: &str = "text-xs text-fg-tertiary";

/// The name of a setting over its description.
#[component]
pub fn SettingText(
    #[props(into)] label: String,
    description: Option<String>,
    /// After the label.
    label_trailing: Option<Element>,
    #[props(default)] class: String,
) -> Element {
    let description = description.filter(|description| !description.is_empty());
    rsx! {
        div { class: "min-w-0 {class}",
            div { class: "flex items-center gap-1.5",
                span { class: SETTING_LABEL_CLASS, {label} }
                {label_trailing}
            }
            if let Some(description) = description {
                p { class: "{SETTING_DESCRIPTION_CLASS} mt-0.5", {description} }
            }
        }
    }
}
