//! Which of the mouse's back and forward buttons dictation has taken, so they do not also change the page.

use indexmap::{IndexMap, IndexSet};
use kangentic_shared_content::keybindings::registry::{effective_combo, mouse_combo_tokens};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NavigationMouseButton {
    Back,
    Forward,
}

pub const PUSH_TO_TALK_ACTION_ID: &str = "dictation.pushToTalk";

/// The buttons a push-to-talk shortcut uses, while dictation is on.
#[must_use]
pub fn push_to_talk_mouse_buttons(enabled: bool, combo: &str) -> IndexSet<NavigationMouseButton> {
    if !enabled {
        return IndexSet::new();
    }
    let tokens = mouse_combo_tokens(combo);
    let buttons = [
        ("Mouse:Back", NavigationMouseButton::Back),
        ("Mouse:Forward", NavigationMouseButton::Forward),
    ];
    let is_used = |(token, _): &(&str, NavigationMouseButton)| tokens.contains(token);
    buttons
        .into_iter()
        .filter(is_used)
        .map(|(_, button)| button)
        .collect()
}

/// The user's push-to-talk shortcut. `hotkey_overrides` are those of the settings, where an empty one counts as
/// none.
#[must_use]
pub fn push_to_talk_combo(hotkey_overrides: Option<&IndexMap<String, String>>) -> &str {
    let has_own = |overrides: &&IndexMap<String, String>| {
        overrides
            .get(PUSH_TO_TALK_ACTION_ID)
            .is_some_and(|combo| !combo.is_empty())
    };
    effective_combo(PUSH_TO_TALK_ACTION_ID, hotkey_overrides.filter(has_own))
}
