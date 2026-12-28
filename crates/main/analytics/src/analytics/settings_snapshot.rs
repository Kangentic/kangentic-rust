//! Which settings differ from their defaults, counted once a run. Only a fixed list of settings is read, and
//! only fixed words leave: a value nobody expected is sent as `other`.

use std::sync::LazyLock;

use indexmap::IndexMap;
use kangentic_shared_content::retrieval::embedding_models::{
    DEFAULT_EMBEDDING_MODEL_ID, EMBEDDING_MODELS,
};
use kangentic_shared_domain::mobile_bridge::resolve_relay_mode;
use kangentic_shared_types::{AppConfig, AppConfigMobileBridge, OrUnknown};
use regex::Regex;
use serde_json::{Value, json};

use super::client::Analytics;
use super::umami::PropValue;
use crate::js;
use crate::outside::BoxError;

/// What is sent for a value that is none of the known ones.
pub const SNAPSHOT_OTHER: &str = "other";
/// The server drops an event with a longer name in it.
pub const MAX_ANALYTICS_PROPERTY_KEY_LENGTH: usize = 40;

/// What a setting may hold.
#[derive(Debug, Clone, Copy)]
pub enum SettingKind {
    Boolean,
    Choice(&'static [&'static str]),
    Number(fn(f64) -> &'static str),
    /// A language, such as `en` or `pt-BR`.
    Language,
}

/// One setting the snapshot reads.
#[derive(Debug, Clone)]
pub struct SnapshotSetting {
    /// Where it is in the config: `agent.idleTimeoutMinutes`.
    pub id: &'static str,
    /// The name it is sent under.
    pub key: &'static str,
    pub kind: SettingKind,
    pub default: Value,
}

#[must_use]
pub fn bucket_concurrent_sessions(value: f64) -> &'static str {
    match value {
        value if value <= 3.0 => "1-3",
        value if value <= 7.0 => "4-7",
        8.0 => "8",
        value if value <= 12.0 => "9-12",
        value if value <= 16.0 => "13-16",
        _ => "17+",
    }
}

#[must_use]
pub fn bucket_idle_timeout_minutes(value: f64) -> &'static str {
    match value {
        value if value <= 0.0 => "0",
        value if value <= 15.0 => "1-15",
        value if value <= 29.0 => "16-29",
        30.0 => "30",
        value if value <= 60.0 => "31-60",
        _ => "61+",
    }
}

#[must_use]
pub const fn bucket_deviation_count(count: usize) -> &'static str {
    match count {
        0 => "0",
        1 => "1",
        2 => "2",
        3..=5 => "3-5",
        _ => "6+",
    }
}

const RELAY_MODE: &str = "mobileBridge.relayMode";

/// The settings, in the order they are sent.
pub static SETTINGS_SNAPSHOT_ALLOWLIST: LazyLock<Vec<SnapshotSetting>> = LazyLock::new(|| {
    static MODELS: LazyLock<Vec<&'static str>> =
        LazyLock::new(|| EMBEDDING_MODELS.iter().map(|model| model.id).collect());
    // Every default is a plain value, so this cannot fail. Without one, a setting reads as changed.
    let defaults = serde_json::to_value(AppConfig::default()).unwrap_or_default();
    let setting = |id: &'static str, kind, unset: Value| SnapshotSetting {
        id,
        key: id,
        kind,
        default: member(&defaults, id).cloned().unwrap_or(unset),
    };
    let number = SettingKind::Number;
    let choice = SettingKind::Choice;
    let boolean = SettingKind::Boolean;
    vec![
        setting("knowledgeGraph.indexingEnabled", boolean, json!(true)),
        setting("knowledgeGraph.enabled", boolean, json!(false)),
        setting(
            "knowledgeGraph.localModel",
            choice(&MODELS),
            json!(DEFAULT_EMBEDDING_MODEL_ID),
        ),
        setting(
            "knowledgeGraph.acceleration",
            choice(&["auto", "gpu", "cpu"]),
            json!("auto"),
        ),
        setting("agent.maxConcurrentSessionsEnabled", boolean, Value::Null),
        setting(
            "agent.maxConcurrentSessions",
            number(bucket_concurrent_sessions),
            Value::Null,
        ),
        setting("agent.autoResumeSessionsOnRestart", boolean, Value::Null),
        setting("agent.idleTimeoutEnabled", boolean, Value::Null),
        setting(
            "agent.idleTimeoutMinutes",
            number(bucket_idle_timeout_minutes),
            Value::Null,
        ),
        // What `resolveBrowserAutomationConfig` gives for a setting nobody made.
        setting("browserAutomation.enabled", boolean, json!(true)),
        setting("browserAutomation.allowEval", boolean, json!(false)),
        SnapshotSetting {
            key: "browserAutomation.localhostOnly",
            ..setting(
                "browserAutomation.restrictNavigationToLocalhost",
                boolean,
                json!(false),
            )
        },
        setting(
            RELAY_MODE,
            choice(&["hosted", "local", "custom"]),
            json!("hosted"),
        ),
        setting("dictation.language", SettingKind::Language, json!("en")),
        setting(
            "windowLightDismiss",
            choice(&["off", "single", "focused", "all"]),
            Value::Null,
        ),
        setting("animationsEnabled", boolean, Value::Null),
        setting("autoUpdate", boolean, Value::Null),
    ]
});

/// `config.agent?.idleTimeoutMinutes`. A value of `null` counts as missing, as it does to every reader.
fn member<'a>(config: &'a Value, id: &str) -> Option<&'a Value> {
    let found = id
        .split('.')
        .try_fold(config, |value, name| value.get(name))?;
    (!found.is_null()).then_some(found)
}

/// The relay this build uses, which is not always the one that was saved.
fn relay_mode(config: &Value, is_dev_build: bool) -> Value {
    let saved = member(config, RELAY_MODE).filter(|value| js::is_truthy(Some(value)));
    if let Some(saved) = saved.filter(|mode| !mode.is_string()) {
        return saved.clone();
    }
    let bridge = AppConfigMobileBridge {
        enabled: None,
        relay_mode: saved.and_then(Value::as_str).map(OrUnknown::from_text),
        // The original asks only whether its `length` is over 0, which a list in a hand-edited file has too.
        relay_url: member(config, "mobileBridge.relayUrl").and_then(|url| match url {
            Value::String(text) => Some(text.clone()),
            Value::Array(items) if !items.is_empty() => Some("a list".to_owned()),
            _ => None,
        }),
    };
    json!(resolve_relay_mode(Some(&bridge), is_dev_build))
}

fn is_language(text: &str) -> bool {
    #[expect(
        clippy::expect_used,
        reason = "the pattern is fixed, and a test runs it"
    )]
    static LANGUAGE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new("^[a-z]{2,3}(-[A-Za-z0-9]{1,8})*$").expect("a fixed pattern"));
    text.len() <= 16 && LANGUAGE.is_match(text)
}

/// The word to send, or `None` for a setting at its default.
fn deviation(setting: &SnapshotSetting, value: &Value) -> Option<String> {
    let word = match (setting.kind, value) {
        (SettingKind::Boolean, Value::Bool(value)) => Some(value.to_string()),
        (SettingKind::Choice(known), Value::String(value)) => {
            known.contains(&value.as_str()).then(|| value.clone())
        }
        (SettingKind::Number(bucket), Value::Number(value)) => {
            let value = value.as_f64()?;
            if setting.default.as_f64() == Some(value) {
                return None;
            }
            Some(bucket(value).to_owned())
        }
        (SettingKind::Language, Value::String(value)) => is_language(value).then(|| value.clone()),
        _ => None,
    };
    if word.is_some() && *value == setting.default {
        return None;
    }
    Some(word.unwrap_or_else(|| SNAPSHOT_OTHER.to_owned()))
}

/// The settings that are not at their default. It reads the config as JSON, because a file can hold a value
/// of the wrong type, which is sent as [`SNAPSHOT_OTHER`].
#[must_use]
pub fn build_settings_snapshot(
    config: &Value,
    is_dev_build: bool,
) -> IndexMap<&'static str, String> {
    let mut snapshot = IndexMap::new();
    for setting in &*SETTINGS_SNAPSHOT_ALLOWLIST {
        let value = if setting.id == RELAY_MODE {
            Some(relay_mode(config, is_dev_build))
        } else {
            member(config, setting.id).cloned()
        };
        if let Some(word) = value.and_then(|value| deviation(setting, &value)) {
            snapshot.insert(setting.key, word);
        }
    }
    snapshot
}

/// Counts the settings that differ. A config that cannot be read sends nothing.
pub fn track_settings_snapshot(
    analytics: &Analytics,
    config: Result<&Value, &BoxError>,
    is_dev_build: bool,
) {
    let config = match config {
        Ok(config) => config,
        Err(error) => {
            tracing::warn!("[ANALYTICS] settings_snapshot failed: {error}");
            return;
        }
    };
    let snapshot = build_settings_snapshot(config, is_dev_build);
    let deviations = bucket_deviation_count(snapshot.len());
    let settings = snapshot.into_iter();
    let settings = settings.map(|(key, word)| (key.to_owned(), PropValue::from(word)));
    let count = ("deviations".to_owned(), PropValue::from(deviations));
    analytics.track_event("settings_snapshot", Some(settings.chain([count]).collect()));
}
