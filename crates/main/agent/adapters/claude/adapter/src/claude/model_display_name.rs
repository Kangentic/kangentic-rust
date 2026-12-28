//! `model-display-name.ts`: the names of Claude's models.

use std::collections::HashSet;
use std::sync::LazyLock;

use indexmap::IndexMap;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_shared_domain::agent::{humanize_model_id, resolve_model_selector, resolve_spaced_model_name};
use kangentic_shared_domain::js;
use kangentic_shared_types::{AgentCapabilities, ModelAliasOption};

fn pattern(source: &str) -> JsRegex {
    JsRegex::new(source, "")
}

/// The model a built `claude` command names. What stands after ` -- ` is the prompt.
#[must_use]
pub fn parse_model_from_claude_command(command: &str) -> Option<&str> {
    static END_OF_OPTIONS: LazyLock<JsRegex> = LazyLock::new(|| pattern(r"\s--\s"));
    static MODEL_FLAG: LazyLock<JsRegex> =
        LazyLock::new(|| pattern(r#"--model\s+(?:"([^"]+)"|'([^']+)'|(\S+))"#));
    let end_of_options = END_OF_OPTIONS.captures(command).and_then(|found| found.get(0));
    let flags = end_of_options.map_or(command, |end| &command[..end.start()]);
    let found = MODEL_FLAG.captures(flags)?;
    let value = (1..=3).find_map(|group| found.get(group))?.as_str();
    Some(js::trim(value)).filter(|value| !value.is_empty())
}

/// `CLAUDE_MODEL_ID_PATTERN.test(id)`
#[must_use]
pub fn is_claude_model_id(id: &str) -> bool {
    // With the flag `u` a character counts once, however long it is in UTF-16.
    (1..=256).contains(&id.chars().count()) && !id.contains(js::is_space)
}

/// `CLAUDE_ALIAS_ID_PATTERN.exec(id)?.[1]`: the word of an alias such as `opus` or `opus[1m]`.
#[must_use]
pub fn claude_alias_word(id: &str) -> Option<&str> {
    let word = id.strip_suffix("[1m]").unwrap_or(id);
    let is_word = !word.is_empty() && word.bytes().all(|byte| byte.is_ascii_lowercase());
    is_word.then_some(word)
}

/// The `claude-` name inside an id a cloud provider puts words around.
#[must_use]
pub fn claude_core_of(model_id: &str) -> Option<&str> {
    static CORE: LazyLock<JsRegex> = LazyLock::new(|| pattern(r"(?:^|[./:])(claude-.*)$"));
    CORE.group(model_id, 1)
}

/// The name a person reads, or `None` for an id that says nothing.
#[must_use]
pub fn humanize_claude_model_id(model_id: &str) -> Option<String> {
    static REVISION_TAIL: LazyLock<JsRegex> = LazyLock::new(|| pattern(r"-v\d+(?::\d+)?(?=\[|$)"));
    static DATE_TAIL: LazyLock<JsRegex> = LazyLock::new(|| pattern(r"@\d{8}(?=\[|$)"));
    match claude_core_of(model_id) {
        None => humanize_model_id(model_id),
        Some(core) => humanize_model_id(&DATE_TAIL.replace(&REVISION_TAIL.replace(core, ""), "")),
    }
}

/// A model with the name it is shown under.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfiguredModel {
    pub id: String,
    pub display_name: String,
}

#[must_use]
pub fn configured_model_from_claude_command(command: &str) -> Option<ConfiguredModel> {
    let id = parse_model_from_claude_command(command)?;
    Some(ConfiguredModel {
        id: id.to_owned(),
        display_name: humanize_claude_model_id(id)?,
    })
}

/// The name of each model. One the CLI names itself keeps that name, and one with no name is left out.
#[must_use]
pub fn build_model_display_names<'id>(
    models: impl IntoIterator<Item = &'id str>,
    cli_names: &IndexMap<String, String>,
) -> IndexMap<String, String> {
    let named = |id: &'id str| {
        let name = match cli_names.get(id) {
            Some(name) => Some(name.clone()).filter(|name| !name.is_empty()),
            None => humanize_claude_model_id(id),
        };
        Some((id.to_owned(), name?))
    };
    models.into_iter().filter_map(named).collect()
}

/// A model as `claude --model` takes it. `known_alias_ids` are the aliases the CLI was seen to offer.
#[must_use]
pub fn to_claude_model_argument(model: &str, known_alias_ids: &HashSet<String>) -> String {
    let written = js::trim(model);
    if written.contains(js::is_space) {
        return resolve_spaced_model_name(written);
    }
    let converted = resolve_model_selector(written);
    if known_alias_ids.contains(&converted) {
        converted
    } else {
        written.to_owned()
    }
}

/// The fields of the capabilities that are about models. The others are empty.
#[must_use]
pub fn build_model_capability_fields(
    models: Vec<String>,
    aliases: Vec<ModelAliasOption>,
    cli_names: &IndexMap<String, String>,
) -> AgentCapabilities {
    let ids = models.iter().chain(aliases.iter().map(|alias| &alias.id));
    let model_display_names = build_model_display_names(ids.map(String::as_str), cli_names);
    AgentCapabilities {
        models: Some(models),
        model_display_names: Some(model_display_names),
        model_aliases: (!aliases.is_empty()).then_some(aliases),
        ..AgentCapabilities::default()
    }
}
