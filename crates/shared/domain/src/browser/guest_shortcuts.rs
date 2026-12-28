//! App shortcuts typed into a Browser pane's page, where the app's own key handling does not see them.

use kangentic_shared_types::{GuestBrowserShortcut, StringEnum};
use serde::{Deserialize, Serialize};

/// The shortcuts that work inside a page. Only ones the user cannot rebind, because this reads no settings.
pub const GUEST_INTERCEPTED_BROWSER_SHORTCUTS: &[GuestBrowserShortcut] = GuestBrowserShortcut::ALL;

/// A key event as Chromium reports it for a page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GuestKeyInput {
    /// `keyDown`, `keyUp` or `char`.
    #[serde(rename = "type")]
    pub kind: String,
    pub key: String,
    pub code: String,
    pub control: bool,
    pub meta: bool,
    pub shift: bool,
    pub alt: bool,
    /// The key is part of a character still being composed.
    #[serde(default)]
    pub is_composing: bool,
}

/// The keyboard shortcuts of the app, which `shared-content` ports.
pub trait Shortcuts {
    /// The keys of a shortcut: `Mod+Shift+M`. Empty when it has none.
    fn effective_combo(&self, id: &str) -> String;
    /// Whether the event's key and modifiers are exactly these keys.
    fn matches_combo(&self, input: &GuestKeyInput, combo: &str, is_mac: bool) -> bool;
}

/// The shortcut a key event in a page stands for.
#[must_use]
pub fn guest_shortcut_for(
    input: &GuestKeyInput,
    is_mac: bool,
    shortcuts: &impl Shortcuts,
) -> Option<GuestBrowserShortcut> {
    if input.kind != "keyDown" || input.is_composing {
        return None;
    }
    GUEST_INTERCEPTED_BROWSER_SHORTCUTS
        .iter()
        .copied()
        .find(|shortcut| {
            let combo = shortcuts.effective_combo(StringEnum::as_str(*shortcut));
            // `Mod` is one of the two keys. The other one pressed with it is another shortcut.
            let other_modifier = if is_mac { input.control } else { input.meta };
            let uses_mod = combo
                .split('+')
                .any(|part| part.eq_ignore_ascii_case("mod"));
            let excluded = combo.is_empty() || (uses_mod && other_modifier);
            !excluded && shortcuts.matches_combo(input, &combo, is_mac)
        })
}
