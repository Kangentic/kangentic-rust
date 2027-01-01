//! The settings of a column that take one of a few words: `column-enums.ts`.

use serde_json::Value;

use crate::error::{Result, decline};
use crate::js::to_text;

pub(crate) const VALID_PERMISSION_MODES: &[&str] = &[
    "default",
    "plan",
    "acceptEdits",
    "dontAsk",
    "bypassPermissions",
    "auto",
];
pub(crate) const VALID_SESSION_TARGETS: &[&str] = &["main", "isolated"];
pub(crate) const VALID_SESSION_SPAWN_STRATEGIES: &[&str] =
    &["create_or_resume", "always_spawn_new"];
pub(crate) const VALID_AUTO_COMMAND_MODES: &[&str] = &["immediate", "deferred"];
pub(crate) const VALID_PLAN_APPROVALS: &[&str] = &["automatic", "manual"];

/// `COLUMN_ENUM_FIELDS`: the words a setting takes, by the name of its argument.
pub(crate) fn enum_words(field: &str) -> Option<&'static [&'static str]> {
    Some(match field {
        "permissionMode" => VALID_PERMISSION_MODES,
        "sessionTarget" => VALID_SESSION_TARGETS,
        "sessionSpawnStrategy" => VALID_SESSION_SPAWN_STRATEGIES,
        "autoCommandMode" => VALID_AUTO_COMMAND_MODES,
        "planApproval" => VALID_PLAN_APPROVALS,
        _ => return None,
    })
}

/// `parseEnumParam`: the word, when it is one of the valid ones.
pub(crate) fn parse_enum_param<'a>(
    raw: Option<&'a Value>,
    valid: &[&str],
    param_name: &str,
) -> Result<&'a str> {
    match raw.and_then(Value::as_str) {
        Some(word) if valid.contains(&word) => Ok(word),
        _ => decline(format!(
            "Invalid {param_name} \"{}\". Valid values: {}.",
            to_text(raw),
            valid.join(", ")
        )),
    }
}
