//! What an account takes from the default home's `.claude.json` and `settings.json`, and what stays its own.

use std::collections::{HashMap, HashSet};

use kangentic_agent_launch::accounts::DeriveContext;
use kangentic_agent_launch::folders::is_kangentic_made_folder;
use kangentic_agent_launch::text::without_byte_order_mark;
use kangentic_shared_domain::js;
use serde_json::{Value, json};

use crate::json::{self, Record};

/// What Claude resets at a sign-out, the ids of an install, and caches. These stay the account's own.
///
/// `fullscreenBootPending` is about one process and one folder. The record of another folder would read as a failed
/// start of this one.
const ACCOUNT_BOUND_KEYS: [&str; 26] = [
    "oauthAccount",
    "userID",
    "machineID",
    "primaryApiKey",
    "firstStartTime",
    "firstStartVersion",
    "claudeCodeFirstTokenDate",
    "subscriptionNoticeCount",
    "hasAvailableSubscription",
    "additionalModelOptionsCache",
    "additionalModelOptionsAnsweredAt",
    "additionalModelCostsCache",
    "modelAccessCache",
    "orgModelDefaultCache",
    "cachedArtifactRoster",
    "artifactRosterDenied",
    "lastSeenOrgDefaultUpdatedAt",
    "clientDataCache",
    "clientDataCacheSlots",
    "autoCompactWindowsCache",
    "cachedUsageUtilization",
    "metricsStatusCache",
    "metricsStatusCacheByPrincipal",
    "githubWebConnectionStatusCache",
    "startupPrefetchedAt",
    "fullscreenBootPending",
];

/// The settings Claude keeps in `.claude.json` instead of `settings.json`. The list only decides what is reported.
const GLOBAL_CONFIG_KEYS: [&str; 10] = [
    "autoConnectIde",
    "autoInstallIdeExtension",
    "claudeInChromeDefaultEnabled",
    "copyFullResponse",
    "copyOnSelect",
    "defaultToAgentsView",
    "diffTool",
    "externalEditorContext",
    "leftArrowOpensAgents",
    "prStatusFooterEnabled",
];

/// What a user sets for one folder. The rest of its entry is Claude's own record of the last run there.
const PROJECT_USER_FIELDS: [&str; 5] = [
    "mcpServers",
    "allowedTools",
    APPROVED_SERVERS,
    "disabledMcpjsonServers",
    "disabledMcpServers",
];
const APPROVED_SERVERS: &str = "enabledMcpjsonServers";

/// The app approves this server in every folder it starts an agent in, so it is nothing a user set.
const KANGENTIC_MCP_SERVER: &str = "kangentic";

const TRUST: &str = "hasTrustDialogAccepted";

fn is_account_bound(key: &str) -> bool {
    ACCOUNT_BOUND_KEYS.contains(&key)
        || key.contains("Cache")
        || key.starts_with("cached")
        || key.starts_with("passes")
}

fn user_server_part(name: &str) -> String {
    format!("mcpServers/{name}")
}

/// A field as a part: nothing for an empty list or map, and a list of names always in the same order.
fn user_field_value(field: &str, value: &Value) -> Option<Value> {
    match value {
        Value::Null => None,
        Value::Array(items) => {
            let is_ours =
                |item: &&Value| field == APPROVED_SERVERS && **item == KANGENTIC_MCP_SERVER;
            let mut items: Vec<Value> = items
                .iter()
                .filter(|item| !is_ours(item))
                .cloned()
                .collect();
            if items.iter().all(Value::is_string) {
                items.sort_by(|left, right| {
                    let (left, right) = (left.as_str(), right.as_str());
                    js::compare_units(left.unwrap_or_default(), right.unwrap_or_default())
                });
            }
            (!items.is_empty()).then_some(Value::Array(items))
        }
        Value::Object(members) => (!members.is_empty()).then(|| value.clone()),
        other => Some(other.clone()),
    }
}

/// Adds what a user set for one folder.
fn add_project_parts(parts: &mut Record, folder: &str, entry: &Value) {
    let Some(entry) = entry.as_object() else {
        return;
    };
    for field in PROJECT_USER_FIELDS {
        if let Some(value) = entry
            .get(field)
            .and_then(|value| user_field_value(field, value))
        {
            parts.insert(format!("projects/{folder}/{field}"), value);
        }
    }
}

/// What a user sets in a `.claude.json`: each MCP server, what they approved in each folder, and the settings Claude
/// keeps there. What Claude writes by itself in every session is not here, or every start would report a change.
#[must_use]
pub fn claude_user_config_parts(state: &Record) -> Record {
    let mut parts = Record::new();
    for key in GLOBAL_CONFIG_KEYS {
        if let Some(value) = state.get(key) {
            parts.insert(format!("config/{key}"), value.clone());
        }
    }
    for (name, server) in json::object(state, "mcpServers").into_iter().flatten() {
        parts.insert(user_server_part(name), server.clone());
    }
    for (folder, entry) in json::object(state, "projects").into_iter().flatten() {
        add_project_parts(&mut parts, folder, entry);
    }
    parts
}

/// Whether each entry of this map in the settings is a part of its own.
fn is_map_by_entry(key: &str) -> bool {
    matches!(key, "env" | "enabledPlugins")
}

const PERMISSIONS: &str = "permissions";

/// The rules of a list, each a part of its own. `None` for a list that is empty or holds something else.
fn rules_of<'value>(key: &str, value: &'value Value) -> Option<Vec<&'value str>> {
    let rules = value.as_array().filter(|rules| !rules.is_empty())?;
    matches!(key, "allow" | "deny" | "ask").then(|| rules.iter().map(Value::as_str).collect())?
}

/// What a user sets in `settings.json`: each key, and for variables, plugins and permission rules each one of them.
/// [`settings_from_parts`] reads the names back.
#[must_use]
pub fn claude_settings_parts(settings: &Record) -> Record {
    let mut parts = Record::new();
    for (key, value) in settings {
        match value.as_object().filter(|members| !members.is_empty()) {
            Some(members) if is_map_by_entry(key) => {
                for (name, entry) in members {
                    parts.insert(format!("{key}/{name}"), entry.clone());
                }
            }
            Some(permissions) if key == PERMISSIONS => {
                for (list, value) in permissions {
                    let Some(rules) = rules_of(list, value) else {
                        parts.insert(format!("{PERMISSIONS}/{list}"), value.clone());
                        continue;
                    };
                    for rule in rules {
                        parts.insert(format!("{PERMISSIONS}/{list}/{rule}"), json!(true));
                    }
                }
            }
            _ => {
                parts.insert(key.clone(), value.clone());
            }
        }
    }
    parts
}

/// The text of a `settings.json` as an object. Some editors on Windows save a byte order mark before it.
#[must_use]
pub fn parse_settings_text(text: &str) -> Option<Record> {
    json::parse_record(without_byte_order_mark(text))
}

/// The map at a key. Anything else there gives way to an empty one.
fn map_at<'record>(record: &'record mut Record, key: &str) -> Option<&'record mut Record> {
    let value = record.entry(key).or_insert(Value::Null);
    if !value.is_object() {
        *value = Value::Object(Record::new());
    }
    value.as_object_mut()
}

/// The settings that [`claude_settings_parts`] took apart, in the order of the parts.
fn settings_from_parts(parts: Record) -> Record {
    let mut settings = Record::new();
    // The rules that are in each list, so a long list is not searched for each of them.
    let mut written: HashMap<String, HashSet<String>> = HashMap::new();
    for (part, value) in parts {
        let entry = part
            .split_once('/')
            .filter(|(head, _)| is_map_by_entry(head) || *head == PERMISSIONS);
        let Some((head, name)) = entry else {
            if part == PERMISSIONS {
                written.clear();
            }
            settings.insert(part, value);
            continue;
        };
        let Some(map) = map_at(&mut settings, head) else {
            continue;
        };
        let Some((list, rule)) = name.split_once('/').filter(|_| head == PERMISSIONS) else {
            if head == PERMISSIONS {
                written.remove(name);
            }
            map.insert(name.to_owned(), value);
            continue;
        };
        let rules = map.entry(list).or_insert(Value::Null);
        if !rules.is_array() {
            *rules = Value::Array(Vec::new());
        }
        let Value::Array(rules) = rules else { continue };
        let written = written.entry(list.to_owned()).or_insert_with(|| {
            let rules = rules.iter().filter_map(Value::as_str);
            rules.map(str::to_owned).collect()
        });
        if written.insert(rule.to_owned()) {
            rules.push(json!(rule));
        }
    }
    settings
}

/// The `settings.json` of an account: the default home's, with each part that only the account changed as the account
/// has it. Its own rules come after the home's.
#[must_use]
pub fn derive_claude_settings(
    source: &Record,
    current: &Record,
    context: &DeriveContext,
) -> Record {
    if context.account_own_parts.is_empty() {
        return source.clone();
    }
    let account_parts = claude_settings_parts(current);
    let mut parts = claude_settings_parts(source);
    for part in &context.account_own_parts {
        match account_parts.get(part) {
            Some(value) => {
                parts.insert(part.clone(), value.clone());
            }
            None => {
                parts.shift_remove(part);
            }
        }
    }
    settings_from_parts(parts)
}

/// `{ ...own, ...home }`
fn merged(own: &Record, home: &Record) -> Record {
    let mut merged = own.clone();
    merged.extend(home.iter().map(|(key, value)| (key.clone(), value.clone())));
    merged
}

/// The folders of both. One the user trusted on the account stays trusted.
///
/// The app trusts a folder it made in the default home first. So one of those that the home does not have any more was
/// taken out of it, and goes from the account too. No other folder is judged, because a user may have trusted it on the
/// account alone.
fn merged_projects(own: &Record, home: &Record, context: &mut DeriveContext) -> Record {
    let mut projects = merged(own, home);
    for (folder, entry) in own {
        if is_kangentic_made_folder(folder) && !home.contains_key(folder) {
            projects.shift_remove(folder);
            let mut parts = Record::new();
            add_project_parts(&mut parts, folder, entry);
            context
                .discarded_parts
                .extend(parts.into_iter().map(|(part, _)| part));
        }
    }
    for folder in home.keys() {
        let trusted = json::object(own, folder).is_some_and(|entry| json::is_true(entry, TRUST));
        if trusted && let Some(Value::Object(entry)) = projects.get_mut(folder) {
            entry.insert(TRUST.to_owned(), json!(true));
        }
    }
    projects
}

/// The `.claude.json` of an account: every answer of the default home, and the account's own login and caches. An MCP
/// server the home had and removed goes from the account too.
#[must_use]
pub fn derive_claude_account_state(
    source: &Record,
    current: &Record,
    context: &mut DeriveContext,
) -> Record {
    let mut next = current.clone();
    for (key, value) in source {
        if is_account_bound(key) {
            continue;
        }
        let both = value.as_object().zip(json::object(current, key));
        let value = match both {
            Some((home, own)) if key == "projects" => {
                Value::Object(merged_projects(own, home, context))
            }
            Some((home, own)) if key == "mcpServers" => Value::Object(merged(own, home)),
            _ => value.clone(),
        };
        next.insert(key.clone(), value);
    }
    // After the loop, because a home that removed its last server has no `mcpServers` to visit.
    if !context.removed_from_home.is_empty()
        && let Some(Value::Object(servers)) = next.get_mut("mcpServers")
    {
        servers.retain(|name, _| !context.removed_from_home.contains(&user_server_part(name)));
    }
    next
}
