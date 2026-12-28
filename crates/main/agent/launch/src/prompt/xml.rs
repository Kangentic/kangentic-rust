//! The elements a prompt is written in.

use kangentic_shared_types::Number;

use crate::js::{self, Pattern};

#[must_use]
pub fn escape_xml(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            other => escaped.push(other),
        }
    }
    escaped
}

fn unescape_xml(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

#[derive(Debug, Clone, Default)]
pub struct TaskXmlInput {
    pub title: String,
    pub description: String,
    pub artifacts: Vec<TaskXmlArtifact>,
}

#[derive(Debug, Clone)]
pub struct TaskXmlArtifact {
    pub url: String,
    pub name: String,
    pub platform: Option<String>,
}

#[must_use]
pub fn build_task_xml(input: &TaskXmlInput) -> String {
    let mut lines = vec!["<task>".to_owned()];
    lines.push(format!("  <title>{}</title>", escape_xml(&input.title)));
    push_description(&mut lines, &input.description);
    if !input.artifacts.is_empty() {
        lines.push("  <artifacts>".to_owned());
        for artifact in &input.artifacts {
            let platform = artifact
                .platform
                .as_deref()
                .filter(|platform| !platform.is_empty());
            let platform = platform.map_or_else(String::new, |platform| {
                format!(" platform=\"{}\"", escape_xml(platform))
            });
            lines.push(format!(
                "    <artifact name=\"{}\"{platform}>{}</artifact>",
                escape_xml(&artifact.name),
                escape_xml(&artifact.url)
            ));
        }
        lines.push("  </artifacts>".to_owned());
    }
    lines.push("</task>".to_owned());
    lines.join("\n")
}

/// The description, whose lines are not indented because that would change the code in them.
fn push_description(lines: &mut Vec<String>, description: &str) {
    let body = js::trim_end(description);
    if body.is_empty() {
        return;
    }
    if body.contains('\n') {
        lines.push("  <description>".to_owned());
        lines.push(escape_xml(body));
        lines.push("  </description>".to_owned());
    } else {
        lines.push(format!("  <description>{}</description>", escape_xml(body)));
    }
}

#[derive(Debug, Clone)]
pub struct BriefXmlInput {
    pub source_task_number: Option<Number>,
    pub title: String,
    pub description: String,
}

/// The task a workflow is planned from.
#[must_use]
pub fn build_brief_xml(input: &BriefXmlInput) -> String {
    let mut lines = vec!["<brief>".to_owned()];
    if let Some(number) = input.source_task_number {
        lines.push(format!("  <source_task>#{number}</source_task>"));
    }
    lines.push(format!("  <title>{}</title>", escape_xml(&input.title)));
    push_description(&mut lines, &input.description);
    lines.push("</brief>".to_owned());
    lines.join("\n")
}

#[derive(Debug, Clone)]
pub struct HandoffXmlInput {
    pub source_display_name: String,
    pub session_file_path: Option<String>,
    pub target_has_mcp_access: bool,
}

/// What an agent is told when it takes over from another one.
#[must_use]
pub fn build_handoff_xml(input: &HandoffXmlInput) -> String {
    let session_file_path = input
        .session_file_path
        .as_deref()
        .filter(|path| !path.is_empty());
    let mut lines = vec![format!(
        "You are continuing work on this task that was previously handled by {}.",
        input.source_display_name
    )];
    if session_file_path.is_some() {
        lines.push(
            "Read the prior session history for context on what was done, decisions made, and current state."
                .to_owned(),
        );
        if input.target_has_mcp_access {
            lines.push(
                "You can also use the `kangentic_get_session_history` MCP tool to read the prior session content directly."
                    .to_owned(),
            );
        }
    } else {
        lines.push(
            "No session history file is available. Check `git log` for prior changes on this branch."
                .to_owned(),
        );
    }
    lines.push(String::new());
    lines.push("<handoff_context>".to_owned());
    lines.push(format!(
        "  <source_agent>{}</source_agent>",
        escape_xml(&input.source_display_name)
    ));
    lines.push(match session_file_path {
        Some(path) => format!("  {}", session_history_path(path)),
        None => "  <session_history_path />".to_owned(),
    });
    lines.push("</handoff_context>".to_owned());
    lines.join("\n")
}

fn session_history_path(path: &str) -> String {
    format!(
        "<session_history_path>{}</session_history_path>",
        escape_xml(path)
    )
}

/// Writes the handoff's file path the way the receiving agent's place reaches it.
#[must_use]
pub fn map_handoff_session_path(handoff_xml: &str, map: impl FnOnce(&str) -> String) -> String {
    static SESSION_HISTORY_PATH_ELEMENT: Pattern =
        Pattern::new(r"<session_history_path>([^<]*)</session_history_path>");
    let Some(found) = SESSION_HISTORY_PATH_ELEMENT.find(handoff_xml) else {
        return handoff_xml.to_owned();
    };
    let escaped_path = found.group(1).map_or("", |path| &handoff_xml[path]);
    [
        &handoff_xml[..found.start()],
        &session_history_path(&map(&unescape_xml(escaped_path))),
        &handoff_xml[found.end()..],
    ]
    .concat()
}
