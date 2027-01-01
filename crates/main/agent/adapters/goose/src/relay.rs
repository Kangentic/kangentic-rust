//! `mcp-relay.ts`: the app's own tools, as an extension Goose starts.

use std::collections::HashSet;
use std::sync::LazyLock;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::hooks::hook_utils::HookScript;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_shared_domain::js::is_space;
use kangentic_shared_domain::utils::is_unix_like_shell;

use super::session_store::GooseSavedExtension;
use crate::spawn::SpawnOptions;

pub(super) const GOOSE_RELAY_NAME: &str = "kangentic";

/// `gooseMcpWiringEnabled(options)`: the server's address and token when this launch gets the app's tools. A Goose
/// elsewhere reaches them through its session's folder, so it needs one.
pub(super) fn goose_mcp_wiring<'a>(options: &SpawnOptions<'a>) -> Option<(&'a str, &'a str)> {
    let url = crate::spawn::full(options.mcp_server_url)?;
    let token = crate::spawn::full(options.mcp_server_token)?;
    let is_reachable = options.cli_target.is_none() || options.events_output_path().is_some();
    (options.mcp_server_enabled != Some(false) && is_reachable).then_some((url, token))
}

/// `gooseWord(word, shell)`: the word in quotes that Goose's own splitter takes off. `None` when no quotes get it
/// there through this shell.
pub(super) fn goose_word(word: &str, shell: Option<&str>, platform: Platform) -> Option<String> {
    if word.contains('"') {
        return None;
    }
    if !word.chars().any(is_space) {
        return Some(word.to_owned());
    }
    if !word.contains('\'') {
        return Some(format!("'{word}'"));
    }
    let keeps_double_quotes =
        crate::spawn::full(shell).map_or(!platform.is_windows(), is_unix_like_shell);
    keeps_double_quotes.then(|| format!("\"{word}\""))
}

/// `extensionKey(name)`: Goose compares the names of extensions so, and a name that is taken ends the launch.
fn extension_key(name: &str) -> String {
    let kept = name.chars().filter(|letter| !is_space(*letter));
    let plain = kept.map(|letter| match letter {
        'A'..='Z' | 'a'..='z' | '0'..='9' | '_' | '-' => letter.to_ascii_lowercase(),
        _ => '_',
    });
    plain.collect()
}

/// `freeRelayName(taken)`
pub(super) fn free_relay_name<'name>(taken: impl IntoIterator<Item = &'name str>) -> String {
    let taken: HashSet<String> = taken.into_iter().map(extension_key).collect();
    let numbered = (2_u32..).map(|next| format!("{GOOSE_RELAY_NAME}_{next}"));
    let mut names = std::iter::once(GOOSE_RELAY_NAME.to_owned()).chain(numbered);
    names
        .find(|name| !taken.contains(name))
        .unwrap_or_else(|| GOOSE_RELAY_NAME.to_owned())
}

/// The names in Goose's `config.yaml`, and every other indented key of it. One too many only skips a name.
#[must_use]
pub fn goose_configured_names(config: &str) -> Vec<String> {
    static NAME_LINE: LazyLock<JsRegex> = LazyLock::new(|| {
        JsRegex::new(
            r#"^[ \t]+(?:name:[ \t]*)?(["']?)([^"'\s:#][^"':#\r\n]*)\1[ \t]*:?[ \t]*(?:#.*)?\r?$"#,
            "gm",
        )
    });
    let names = NAME_LINE.captures_iter(config);
    names
        .filter_map(|found| Some(found.get(2)?.as_str().to_owned()))
        .collect()
}

/// `resumedRelayName(saved, exists, configured)`: the name for the relay a resumed session is given. `None` when the
/// session starts its saved one again, or when its list cannot be read.
///
/// The original knows its relay by the script in the arguments. This app's is its hook program, which the saved
/// extension has as its command. A session 0.74.0 saved is still known by the script.
#[must_use]
pub fn resumed_relay_name(
    saved: Option<&[GooseSavedExtension]>,
    exists: impl Fn(&str) -> bool,
    configured: &[String],
) -> Option<String> {
    static RELAY_SCRIPT: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"(?:^|[\\/])mcp-relay-bridge\.js$", ""));
    let saved = saved?;
    let is_script = |argument: &String| RELAY_SCRIPT.is_match(argument) && exists(argument);
    let is_program = |extension: &GooseSavedExtension| {
        extension.args == [HookScript::McpRelay.as_str()]
            && extension.command.as_deref().is_some_and(&exists)
    };
    let can_run = saved
        .iter()
        .any(|extension| is_program(extension) || extension.args.iter().any(is_script));
    if can_run {
        return None;
    }
    let names = saved
        .iter()
        .map(|extension| &extension.name)
        .chain(configured);
    Some(free_relay_name(names.map(String::as_str)))
}
