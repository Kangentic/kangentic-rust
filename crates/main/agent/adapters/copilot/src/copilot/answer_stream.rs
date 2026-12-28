//! What Copilot prints while it answers a question without a terminal.

use std::collections::HashSet;

use kangentic_agent_launch::answer::{AnswerFailed, AnswerStreamEvent};
use kangentic_shared_domain::js;
use kangentic_shared_types::Number;

use crate::json::{Record, filled_text, number, object, parse_record, text};
use crate::text::lines;

fn parse(line: &str) -> Option<Record> {
    parse_record(line).filter(|_| line.starts_with('{'))
}

/// A filled text in the record's `data`.
fn field<'record>(record: &'record Record, key: &str) -> Option<&'record str> {
    filled_text(object(record, "data")?, key)
}

/// `createCopilotAnswerReducer()`: one for each run.
#[derive(Debug, Default)]
pub struct CopilotAnswerReducer {
    /// The messages that came in parts. Each comes again as a whole.
    streamed_messages: HashSet<String>,
}

impl CopilotAnswerReducer {
    pub fn read(&mut self, line: &str) -> Option<AnswerStreamEvent> {
        let record = parse(line)?;
        let message_id = || field(&record, "messageId").unwrap_or_default();
        match text(&record, "type")? {
            "assistant.message_delta" => {
                self.streamed_messages.insert(message_id().to_owned());
                let text = field(&record, "deltaContent")?.to_owned();
                Some(AnswerStreamEvent::Text { text })
            }
            "assistant.message" => {
                let text = field(&record, "content")?.to_owned();
                let is_new = !self.streamed_messages.contains(message_id());
                is_new.then_some(AnswerStreamEvent::Text { text })
            }
            "tool.execution_start" => {
                let name = field(&record, "mcpToolName").or_else(|| field(&record, "toolName"))?;
                Some(AnswerStreamEvent::Tool {
                    name: name.to_owned(),
                })
            }
            _ => None,
        }
    }
}

/// `extractCopilotAnswer(stdout)`: the last message with any text. Empty when there is none.
///
/// # Errors
/// When Copilot says that it failed, or reports an error in place of an answer.
pub fn extract_copilot_answer(stdout: &str) -> Result<String, AnswerFailed> {
    let (mut answer, mut error_text) = (String::new(), String::new());
    let mut exit_code = None;
    for record in lines(stdout).filter_map(parse) {
        match text(&record, "type").unwrap_or_default() {
            "assistant.message" => {
                let content = field(&record, "content").map(js::trim).unwrap_or_default();
                if !content.is_empty() {
                    content.clone_into(&mut answer);
                }
            }
            "result" => exit_code = number(&record, "exitCode"),
            kind if kind.ends_with("error") => {
                if let Some(said) = field(&record, "message").or_else(|| field(&record, "error")) {
                    said.clone_into(&mut error_text);
                }
            }
            _ => {}
        }
    }
    if let Some(code) = exit_code.filter(|code| *code != 0.0) {
        return Err(AnswerFailed(if error_text.is_empty() {
            format!("the agent exited {}", Number::new(code))
        } else {
            error_text
        }));
    }
    if answer.is_empty() && !error_text.is_empty() {
        return Err(AnswerFailed(error_text));
    }
    Ok(answer)
}
