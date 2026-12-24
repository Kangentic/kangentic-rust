//! What a new conversation is told when the agent no longer has the old one.

use std::fmt::Display;
use std::future::{Future, ready};

use super::budget::units_i64;
use super::{INLINE_PROMPT_BUDGET, KeptPart, TaskXmlInput, build_task_xml, escape_xml, fit_command_line};
use crate::js;

const DESCRIPTION_MAX_CHARS: i64 = 1_800;
const TITLE_MAX_CHARS: i64 = 300;
const GIT_BLOCK_MAX_CHARS: usize = 1_400;
const TAIL_MIN_CHARS: i64 = 400;
const MAX_DESCRIPTION_CUTS: usize = 3;
const ESCAPE_SLACK: i64 = 16;
/// The length of the tail's element and the blank line after it.
const TAIL_WRAPPER: i64 = "<previous_conversation_tail>\n\n</previous_conversation_tail>\n\n".len() as i64;

/// The state of the task's branch.
#[derive(Debug, Clone, Default)]
pub struct RecapGitState {
    pub branch: Option<String>,
    pub commits: Vec<String>,
    pub changes: Vec<String>,
}

/// Where the recap's parts come from. A source left at its default has nothing to say.
pub trait ExpiredConversationRecapSources {
    type Failure: Display + Send;

    fn read_task_summary(
        &self,
        task_id: &str,
    ) -> impl Future<Output = Result<Option<String>, Self::Failure>> + Send {
        let _ = task_id;
        ready(Ok(None))
    }

    /// The end of the old conversation, in at most `max_chars` UTF-16 units.
    fn read_conversation_tail(
        &self,
        agent_session_id: &str,
        max_chars: usize,
    ) -> impl Future<Output = Result<Option<String>, Self::Failure>> + Send {
        let _ = (agent_session_id, max_chars);
        ready(Ok(None))
    }

    fn read_git_state(
        &self,
        cwd: &str,
        base_branch: &str,
    ) -> impl Future<Output = Result<Option<RecapGitState>, Self::Failure>> + Send {
        let _ = (cwd, base_branch);
        ready(Ok(None))
    }
}

/// No source at all, which leaves the task and the pointer to the old conversation.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoRecapSources;

impl ExpiredConversationRecapSources for NoRecapSources {
    type Failure = std::convert::Infallible;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecapMode {
    /// The recap is all the agent is told.
    WholePrompt,
    /// A column's own prompt comes with it.
    Context,
}

#[derive(Debug, Clone, Default)]
pub struct RecapTask {
    pub id: String,
    pub title: String,
    pub description: String,
    pub pr_url: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ExpiredConversationRecapInput {
    pub task: RecapTask,
    pub agent_display_name: String,
    pub previous_agent_session_id: String,
    pub last_active_at: Option<String>,
    pub cwd: String,
    pub base_branch: String,
    pub mode: RecapMode,
    /// How much of the command line the rest of the prompt takes.
    pub reserved_chars: i64,
}

struct RecapBlocks {
    header: String,
    task: Option<String>,
    summary: Option<String>,
    tail: Option<String>,
    git: Option<String>,
    pointer: String,
    closing: Option<&'static str>,
}

impl RecapBlocks {
    fn assemble(&self) -> String {
        let blocks = [
            Some(self.header.as_str()),
            self.task.as_deref(),
            self.summary.as_deref(),
            self.tail.as_deref(),
            self.git.as_deref(),
            Some(self.pointer.as_str()),
            self.closing,
        ];
        let filled: Vec<&str> = blocks
            .into_iter()
            .flatten()
            .filter(|block| !block.is_empty())
            .collect();
        filled.join("\n\n")
    }

    fn length(&self) -> i64 {
        units_i64(&self.assemble())
    }
}

/// The recap, no longer than the command line has room for. Empty when a column's prompt leaves no room for one.
pub async fn build_expired_conversation_recap<Sources: ExpiredConversationRecapSources>(
    input: &ExpiredConversationRecapInput,
    sources: &Sources,
) -> String {
    let whole_prompt = input.mode == RecapMode::WholePrompt;
    let budget = (INLINE_PROMPT_BUDGET as i64 - input.reserved_chars).max(0);
    let title = truncate_end(&without_control_characters(&input.task.title), TITLE_MAX_CHARS);
    let description = without_control_characters(&input.task.description);
    let task_block = |description_cap: i64| {
        whole_prompt.then(|| {
            build_task_xml(&TaskXmlInput {
                title: title.clone(),
                description: truncate_end(&description, description_cap),
                artifacts: Vec::new(),
            })
        })
    };
    let mut description_cap = DESCRIPTION_MAX_CHARS;
    let mut blocks = RecapBlocks {
        header: header(input),
        task: task_block(description_cap),
        summary: None,
        tail: None,
        git: None,
        pointer: format!(
            "Read the previous conversation with the kangentic_get_transcript tool, passing sessionId {}.",
            escape_xml(&input.previous_agent_session_id)
        ),
        closing: whole_prompt.then_some(
            "Reply with a short summary of where the work stands, then wait for the next instruction from the user.",
        ),
    };
    for _ in 0..MAX_DESCRIPTION_CUTS {
        let over = blocks.length() - budget;
        if over <= 0 {
            break;
        }
        description_cap = (description_cap - over - ESCAPE_SLACK).max(0);
        blocks.task = task_block(description_cap);
    }
    if !whole_prompt && blocks.length() > budget {
        return String::new();
    }

    let tail_room = budget - blocks.length() - TAIL_WRAPPER;
    let read_tail = async {
        match usize::try_from(tail_room) {
            Ok(room) if tail_room >= TAIL_MIN_CHARS => {
                read_safely(sources.read_conversation_tail(&input.previous_agent_session_id, room)).await
            }
            _ => None,
        }
    };
    let (summary, git_state, tail) = tokio::join!(
        read_safely(sources.read_task_summary(&input.task.id)),
        read_safely(sources.read_git_state(&input.cwd, &input.base_branch)),
        read_tail,
    );

    let summary = summary.map_or_else(String::new, |summary| without_control_characters(&summary));
    let summary = js::trim(&summary);
    if !summary.is_empty() {
        blocks.summary = Some(format!(
            "<task_summary>\n{}\n</task_summary>",
            escape_xml(summary)
        ));
    }
    if blocks.length() > budget {
        blocks.summary = None;
    }
    blocks.git = git_block(
        git_state.as_ref(),
        &input.base_branch,
        input.task.pr_url.as_deref(),
    );
    if blocks.length() > budget {
        blocks.git = None;
    }
    let tail_room = budget - blocks.length() - TAIL_WRAPPER;
    let tail = tail.map_or_else(String::new, |tail| without_control_characters(&tail));
    let tail = js::trim(&tail);
    if let Ok(room) = usize::try_from(tail_room)
        && tail_room >= TAIL_MIN_CHARS
        && !tail.is_empty()
    {
        let escaped = fit_command_line(&escape_xml(tail), room, KeptPart::End);
        blocks.tail = Some(format!(
            "<previous_conversation_tail>\n{escaped}\n</previous_conversation_tail>"
        ));
    }
    fit_command_line(&blocks.assemble(), INLINE_PROMPT_BUDGET, KeptPart::Start)
}

fn header(input: &ExpiredConversationRecapInput) -> String {
    let last_active = input.last_active_at.as_deref().unwrap_or("");
    let last_active = js::first_units(last_active, 10);
    let first = if last_active.is_empty() {
        "You had a previous conversation on this task.".to_owned()
    } else {
        format!("Your previous conversation on this task was last active on {last_active}.")
    };
    let last = match input.mode {
        RecapMode::WholePrompt => "Below is what Kangentic still holds about the task.",
        RecapMode::Context => "Below is what Kangentic still holds about the task, for context.",
    };
    format!(
        "{first} {} no longer has it, so it cannot be resumed, and this is a new conversation. {last}",
        input.agent_display_name
    )
}

fn git_block(state: Option<&RecapGitState>, base_branch: &str, pr_url: Option<&str>) -> Option<String> {
    let mut lines: Vec<String> = Vec::new();
    let branch = state.and_then(|state| state.branch.as_deref());
    if let Some(branch) = branch.filter(|branch| !branch.is_empty()) {
        lines.push(format!("Branch: {branch}, based on {base_branch}"));
    }
    if let Some(pr_url) = pr_url.filter(|url| !url.is_empty()) {
        lines.push(format!("Pull request: {pr_url}"));
    }
    if let Some(state) = state {
        if state.commits.is_empty() {
            lines.push(format!("No commits on this branch beyond {base_branch}."));
        } else {
            lines.push("Commits on this branch:".to_owned());
            lines.extend(state.commits.iter().cloned());
        }
        if !state.changes.is_empty() {
            lines.push("Uncommitted changes:".to_owned());
            lines.extend(state.changes.iter().cloned());
        }
    }
    let mut kept: Vec<String> = Vec::new();
    let mut used = 0;
    for line in lines {
        let escaped = escape_xml(&without_control_characters(&line));
        used += js::length(&escaped) + 1;
        if used > GIT_BLOCK_MAX_CHARS {
            break;
        }
        kept.push(escaped);
    }
    (!kept.is_empty()).then(|| format!("<branch_state>\n{}\n</branch_state>", kept.join("\n")))
}

fn without_control_characters(text: &str) -> String {
    let kept = text.replace("\r\n", "\n");
    let kept = kept.chars().filter_map(|character| match character {
        '\t' => Some(' '),
        '\n' => Some('\n'),
        other => (!other.is_control()).then_some(other),
    });
    kept.collect()
}

async fn read_safely<Read, Failure: Display>(
    read: impl Future<Output = Result<Option<Read>, Failure>>,
) -> Option<Read> {
    match read.await {
        Ok(found) => found,
        Err(error) => {
            tracing::warn!("[expired-recap] A recap source failed: {error}");
            None
        }
    }
}

fn truncate_end(text: &str, max_chars: i64) -> String {
    if js::length(text) as i64 <= max_chars {
        return text.to_owned();
    }
    let kept = usize::try_from(max_chars - 3).unwrap_or(0);
    format!("{}...", js::first_units(text, kept))
}
