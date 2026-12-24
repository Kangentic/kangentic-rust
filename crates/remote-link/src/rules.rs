//! What this crate needs of `shared-domain`, which has not landed. Its owner hands the functions in.

use serde_json::Value;

/// Rules another crate owns.
#[derive(Debug, Clone, Copy)]
pub struct SharedRules {
    /// `isFishShell`
    pub is_fish_shell: fn(&str) -> bool,
    /// `isNushellShell`
    pub is_nushell_shell: fn(&str) -> bool,
    /// `hostHeldSentence`
    pub host_held_sentence: fn(&str) -> String,
    /// `JSON.stringify(value)`: numbers and key order as JavaScript writes them.
    pub to_json: fn(&Value) -> String,
    /// `JSON.stringify(value, null, 2)`
    pub to_pretty_json: fn(&Value) -> String,
}
