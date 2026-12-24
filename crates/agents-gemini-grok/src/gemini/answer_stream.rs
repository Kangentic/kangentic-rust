//! `answer-stream.ts`: what `--output-format stream-json` prints, and the chat such a run leaves behind.

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli_target::{CliPlace, cli_path_for_target, cli_platform_for_target};
use kangentic_agent_launch::answer::{AnswerFailed, AnswerStreamEvent};
use kangentic_shared_domain::js;
use serde_json::Value;

use super::home::gemini_home_directory;
use crate::Machine;
use crate::disk::names_in;
use crate::json::{Record, filled_text, object, parse_record, text};
use crate::text::lines;

fn parse(line: &str) -> Option<Record> {
    line.starts_with('{').then(|| parse_record(line))?
}

fn is_said_by_agent(record: &Record) -> bool {
    text(record, "type") == Some("message") && text(record, "role") == Some("assistant")
}

/// `geminiAnswerEvents(line)`: what a line of the stream shows while the answer comes in.
#[must_use]
pub fn gemini_answer_events(line: &str) -> Vec<AnswerStreamEvent> {
    let Some(record) = parse(line) else {
        return Vec::new();
    };
    let said = filled_text(&record, "content").filter(|_| is_said_by_agent(&record));
    if let Some(said) = said {
        let text = said.to_owned();
        return vec![AnswerStreamEvent::Text { text }];
    }
    let tool = filled_text(&record, "tool_name").filter(|_| text(&record, "type") == Some("tool_use"));
    let event = tool.map(|name| AnswerStreamEvent::Tool {
        name: name.to_owned(),
    });
    event.into_iter().collect()
}

/// `extractGeminiAnswer(stdout)`: what the agent said after its last tool.
///
/// # Errors
/// When the run reports an error.
pub fn extract_gemini_answer(stdout: &str) -> Result<String, AnswerFailed> {
    let mut since_last_tool = String::new();
    let mut error_text = String::new();
    let mut failed = false;
    for record in lines(stdout).filter_map(parse) {
        let content = text(&record, "content").filter(|_| is_said_by_agent(&record));
        if let Some(content) = content {
            since_last_tool.push_str(content);
            continue;
        }
        match text(&record, "type") {
            Some("tool_use" | "tool_result") => since_last_tool.clear(),
            Some("result") => {
                failed = text(&record, "status") == Some("error");
                let message = object(&record, "error").and_then(|error| text(error, "message"));
                if let Some(message) = message {
                    message.clone_into(&mut error_text);
                }
            }
            _ => {}
        }
    }
    if failed {
        return Err(AnswerFailed(if error_text.is_empty() {
            "the agent reported an error".to_owned()
        } else {
            error_text
        }));
    }
    Ok(js::trim(&since_last_tool).to_owned())
}

fn registry_key(path: &str, platform: Platform) -> String {
    let forward = path.replace('\\', "/");
    let forward = forward.trim_end_matches('/');
    if platform.is_windows() {
        forward.to_lowercase()
    } else {
        forward.to_owned()
    }
}

/// What Gemini's registry calls a project. `Some(None)` is a name that is no text, for which the original throws.
fn registered_slug(registry: &Record, cwd: &str, platform: Platform) -> Option<Option<String>> {
    let wanted = registry_key(cwd, platform);
    let mut projects = object(registry, "projects")?.iter();
    let (_, slug) = projects.find(|(path, _)| registry_key(path, platform) == wanted)?;
    Some(slug.as_str().map(str::to_owned))
}

/// `removeGeminiChat(cwd, sessionId, place)`: takes away the chat of a run that only answered a question.
pub fn remove_gemini_chat(machine: &Machine, cwd: &str, session_id: &str, place: Option<&CliPlace>) {
    let (disk, platform) = (&*machine.disk, machine.platform);
    let home = gemini_home_directory(machine, place);
    let registry = disk.read_text(&platform.join(&[&home, "projects.json"]));
    let registry = registry.ok().and_then(|text| parse_record(&text));
    let in_registry = registry.and_then(|registry| {
        let cwd = match place {
            Some(_) => cli_path_for_target(cwd, place, platform),
            None => cwd.to_owned(),
        };
        registered_slug(&registry, &cwd, cli_platform_for_target(place, platform))
    });
    let slug = match in_registry {
        Some(None) => return,
        Some(Some(slug)) => slug,
        None => platform.basename(cwd).to_owned(),
    };
    let chats = platform.join(&[&home, "tmp", &slug, "chats"]);
    let short_id = js::first_units(session_id, 8);
    let names = names_in(disk, platform, &chats).unwrap_or_default();
    let is_of_run =
        |name: &String| name == session_id || name.starts_with("session-") && name.contains(short_id);
    for name in names.iter().filter(|name| is_of_run(name)) {
        // The answer is already there, so a chat that stays does no harm.
        let _ = disk.remove_tree(&platform.join(&[&chats, name]));
    }
}

/// Whether a value is an object that names one of Gemini's answers.
pub(super) fn as_gemini_message(value: &Value) -> Option<&Record> {
    value
        .as_object()
        .filter(|message| text(message, "type") == Some("gemini"))
}
