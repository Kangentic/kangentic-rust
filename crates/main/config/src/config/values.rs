//! Settings as the JSON they are saved as. The file can hold keys this version does not know, and they stay.

use std::path::Path;

use kangentic_protocol::wire::json_value::parse_json;
use kangentic_shared_domain::terminal::native_terminal_defaults;
use kangentic_shared_types::AppConfig;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::disk::Disk;

/// Settings, or a part of them, by their names in the file.
pub type Values = Map<String, Value>;

/// This system, by the name Node gives it.
#[must_use]
pub fn platform_name() -> &'static str {
    if cfg!(windows) {
        "win32"
    } else if cfg!(target_os = "macos") {
        "darwin"
    } else {
        "linux"
    }
}

/// `JSON.parse` of a file's bytes, read as text the way Node does. None when it is no JSON.
pub(crate) fn parse(content: &[u8]) -> Option<Value> {
    parse_json(&String::from_utf8_lossy(content)).ok()
}

/// The file's JSON, or None when it cannot be read or is none.
pub(crate) fn read_json(disk: &dyn Disk, path: &Path) -> Option<Value> {
    parse(&disk.read(path).ok()?)
}

pub(crate) fn members(value: Value) -> Option<Values> {
    match value {
        Value::Object(members) => Some(members),
        _ => None,
    }
}

/// The settings of a new install. Its terminals look like the system's own.
pub(super) fn platform_defaults(platform: &str) -> Values {
    let mut defaults = serde_json::to_value(AppConfig::default())
        .ok()
        .and_then(members)
        .unwrap_or_default();
    let native = native_terminal_defaults(platform);
    if let Some(terminal) = defaults.get_mut("terminal").and_then(Value::as_object_mut) {
        terminal.insert("fontFamily".to_owned(), json!(native.font_family));
        terminal.insert("fontSize".to_owned(), json!(native.font_size));
        terminal.insert("cursorStyle".to_owned(), json!(native.cursor_style));
    }
    defaults
}

/// The settings by their types. A value of the wrong type, which only a hand edit leaves, reads as its
/// default. The original hands it on as it is.
#[must_use]
pub fn app_config(values: &Values) -> AppConfig {
    if let Some(config) = typed(values) {
        return config;
    }
    let mut readable = platform_defaults(platform_name());
    for (key, value) in values {
        take(&mut readable, &[key], value);
    }
    typed(&readable).unwrap_or_default()
}

fn typed(values: &Values) -> Option<AppConfig> {
    AppConfig::deserialize(values).ok()
}

/// Puts the value at the path when the settings can still be read with it. Otherwise it tries each member.
fn take(readable: &mut Values, path: &[&str], value: &Value) {
    let mut next = readable.clone();
    let Some((last, folders)) = path.split_last() else {
        return;
    };
    let holder = folders.iter().try_fold(&mut next, |holder, key| {
        holder.get_mut(*key).and_then(Value::as_object_mut)
    });
    let Some(holder) = holder else { return };
    holder.insert((*last).to_owned(), value.clone());
    if typed(&next).is_some() {
        *readable = next;
        return;
    }
    for (key, member) in value.as_object().into_iter().flatten() {
        take(readable, &[path, &[key]].concat(), member);
    }
}

/// The git settings a project can have for itself. The scripts besides the first are not among them.
const OVERRIDABLE_GIT_KEYS: [&str; 11] = [
    "worktreesEnabled",
    "autoCleanup",
    "defaultBaseBranch",
    "copyFiles",
    "initScript",
    "linkNodeModules",
    "linkFolders",
    "holdPromptForInitScript",
    "prAutoRefresh",
    "autoFetch",
    "prBypassCountsAsReady",
];

/// The settings a project can have for itself.
#[must_use]
pub fn pick_overridable_subset(source: &Values) -> Values {
    let mut picked = Values::new();
    for key in ["theme", "themeFollowsSystem", "themeLight", "themeDark"] {
        if let Some(value) = source.get(key) {
            picked.insert(key.to_owned(), value.clone());
        }
    }
    if let Some(mode) = source
        .get("agent")
        .and_then(|agent| agent.get("permissionMode"))
    {
        picked.insert("agent".to_owned(), json!({ "permissionMode": mode }));
    }
    let git: Values = OVERRIDABLE_GIT_KEYS
        .iter()
        .filter_map(|key| Some(((*key).to_owned(), source.get("git")?.get(*key)?.clone())))
        .collect();
    if !git.is_empty() {
        picked.insert("git".to_owned(), Value::Object(git));
    }
    picked
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn picks_what_a_project_can_override() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "overridable-subset") {
            case.assert_returns(&pick_overridable_subset(&case.argument(0)));
        }
    }

    #[test]
    fn one_wrong_value_leaves_the_others() {
        let mut values = platform_defaults("linux");
        let agent = values["agent"].as_object_mut().unwrap();
        agent.insert("maxConcurrentSessions".to_owned(), json!("many"));
        agent.insert("idleTimeoutMinutes".to_owned(), json!(45));
        values.insert("sidebarVisible".to_owned(), json!(false));
        values.insert("cardDensity".to_owned(), json!(["wrong"]));
        assert!(typed(&values).is_none());
        let config = app_config(&values);
        assert!(!config.sidebar_visible);
        assert_eq!(config.agent.idle_timeout_minutes, 45.0);
        assert_eq!(config.agent.max_concurrent_sessions, 8.0);
        assert_eq!(config.card_density, AppConfig::default().card_density);
    }
}
