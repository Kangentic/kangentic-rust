//! Short ways to say what every tab says many times.

use dioxus::prelude::*;
use kangentic_shared_types::{ConfigPatch, Number};
use kangentic_ui_common::page::WebEvent as _;
use kangentic_ui_common::segmented_control::SegmentedControlOption;
use kangentic_ui_kit::{Icon, IconData};
use kangentic_ui_stats_accounts::settings::setting_scope::ScopedUpdate;
use serde::Serialize;
use serde_json::{Map, Value};
use wasm_bindgen::JsCast as _;

/// A part of a card for one setting, with its texts: `<CardToggleRow {...settingProps('id')} ... />`.
macro_rules! tile {
    ($component:ident, $id:literal, { $($rest:tt)* }) => {{
        let setting = kangentic_ui_stats_accounts::setting_props!($id);
        rsx! {
            $component {
                search_id: setting.search_id,
                label: setting.label,
                description: setting.description,
                $($rest)*
            }
        }
    }};
}
pub(crate) use tile;

/// The icon of a card.
pub(crate) fn glyph(icon: IconData) -> Element {
    rsx! {
        Icon { icon, size: 16.0 }
    }
}

/// The settings a card holds, for the search.
pub(crate) fn ids<const COUNT: usize>(ids: [&str; COUNT]) -> Vec<String> {
    ids.map(str::to_owned).to_vec()
}

/// A change of one setting. `path` has a dot between a group and what is in it.
pub(crate) fn change(path: &str, value: impl Serialize) -> ConfigPatch {
    change_at(&path.split('.').collect::<Vec<_>>(), value)
}

/// A change of what stands under these keys. For a key that is data, such as the name of an agent or of a
/// shortcut, which can hold a dot.
pub(crate) fn change_at(keys: &[&str], value: impl Serialize) -> ConfigPatch {
    // Every value a tab saves is a plain one, which can always be written.
    let value = serde_json::to_value(value).unwrap_or_default();
    let patch = keys.iter().rev().fold(value, |inner, key| {
        Value::Object(Map::from_iter([((*key).to_owned(), inner)]))
    });
    match patch {
        Value::Object(patch) => ConfigPatch(patch),
        _ => ConfigPatch::default(),
    }
}

/// Saves what a control was set to.
pub(crate) fn saves<Set: Serialize>(update: ScopedUpdate, path: &'static str) -> impl Fn(Set) {
    move |value| update.save(change(path, value))
}

/// One choice, with a tip that says more about it.
pub(crate) fn choice<Of>(
    value: impl Into<Of>,
    label: String,
    tip: Option<String>,
) -> SegmentedControlOption<Of> {
    SegmentedControlOption {
        value: value.into(),
        label,
        aria_label: None,
        icon: None,
        trailing: None,
        test_id: None,
        tip,
        disabled: false,
        disabled_reason: None,
    }
}

/// A number for a stepper.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a count of agents, toasts, seconds or minutes, which is whole and small"
)]
pub(crate) fn whole(number: Number) -> i64 {
    number.get() as i64
}

/// What was typed in a field that shows `saved`, the text of the settings. React puts that text back after each
/// letter, and the new one shows once it is saved. One that is not saved never shows.
pub(crate) fn typed(event: &FormEvent, saved: &str) -> String {
    let text = event.value();
    let field = event.web().and_then(|event| event.target());
    let field = field.and_then(|field| field.dyn_into::<web_sys::HtmlInputElement>().ok());
    if let Some(field) = field.filter(|_| text != saved) {
        field.set_value(saved);
    }
    text
}

/// Empty text is no value.
pub(crate) fn filled(text: String) -> Option<String> {
    Some(text).filter(|text| !text.is_empty())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_key_can_hold_a_dot() {
        let patch = Value::Object(change_at(&["hotkeyOverrides", "debug.toggleOverlay"], "F2").0);
        assert_eq!(
            patch,
            json!({ "hotkeyOverrides": { "debug.toggleOverlay": "F2" } })
        );
    }

    #[test]
    fn a_change_holds_the_groups_of_its_path() {
        let patch = |path, value: Value| Value::Object(change(path, value).0);
        assert_eq!(patch("theme", json!("night")), json!({ "theme": "night" }));
        assert_eq!(patch("a.b.c", json!(1)), json!({ "a": { "b": { "c": 1 } } }));
    }
}
