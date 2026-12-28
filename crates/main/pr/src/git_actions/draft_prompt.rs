//! `draft-prompt.ts`: asks an agent for a commit message or the description of a pull request.

use kangentic_shared_domain::js;
use kangentic_shared_types::GitDraftKind;

use super::prompt_text::{Keep, block, cut_text};

/// The longest prompt, in UTF-16 units.
pub const DRAFT_PROMPT_MAX_CHARS: usize = 40_000;
const TASK_DESCRIPTION_MAX_CHARS: usize = 4_000;
const COMMITS_MAX_CHARS: usize = 8_000;

const COMMIT_MESSAGE_INSTRUCTIONS: &str = "Write the commit message for the change below.\n\
First line: a summary of at most 72 characters, in the style of the recent commits (including their prefix convention, if they have one).\n\
Then, only if the change needs it, a blank line and a short body that says what changed and why, wrapped at 72 characters.\n\
Reply with the commit message only: no code fence, no quotes, no commentary, no trailers.";
const PULL_REQUEST_INSTRUCTIONS: &str = "Write the description of the pull request below, in Markdown.\n\
Say what it changes and why in one or two short paragraphs or a short list. Do not repeat the title and do not invent test results.\n\
Reply with the description only: no code fence around it, no commentary.";

/// `DraftPromptInput`
#[derive(Debug, Clone, PartialEq)]
pub struct DraftPromptInput {
    /// What to write.
    pub kind: GitDraftKind,
    /// The change.
    pub diff: String,
    /// The first lines of the newest commits, for their style.
    pub recent_subjects: Vec<String>,
    /// The commits of the pull request.
    pub commits: String,
    /// The title of the task.
    pub task_title: Option<String>,
    /// Its description.
    pub task_description: Option<String>,
}

/// `buildDraftPrompt(input)`. The diff takes the room the rest leaves.
#[must_use]
pub fn build_draft_prompt(input: &DraftPromptInput) -> String {
    let filled = |text: &Option<String>| text.clone().filter(|text| !text.is_empty());
    let instructions = match input.kind {
        GitDraftKind::CommitMessage => COMMIT_MESSAGE_INSTRUCTIONS,
        GitDraftKind::PullRequestDescription => PULL_REQUEST_INSTRUCTIONS,
    };
    let mut parts = vec![instructions.to_owned()];
    if let Some(title) = filled(&input.task_title) {
        parts.push(block("task_title", &title));
    }
    if let Some(description) = filled(&input.task_description) {
        let description = cut_text(&description, TASK_DESCRIPTION_MAX_CHARS, Keep::Head);
        parts.push(block("task_description", description));
    }
    if !input.recent_subjects.is_empty() {
        parts.push(block("recent_commits", &input.recent_subjects.join("\n")));
    }
    if !input.commits.is_empty() {
        let commits = cut_text(&input.commits, COMMITS_MAX_CHARS, Keep::Head);
        parts.push(block("commits", commits));
    }
    let room = DRAFT_PROMPT_MAX_CHARS.saturating_sub(js::length(&parts.join("\n\n")) + 100);
    let diff = if js::length(&input.diff) > room {
        format!("{}\n[diff cut]", cut_text(&input.diff, room, Keep::Head))
    } else {
        input.diff.clone()
    };
    parts.push(block("diff", &diff));
    parts.join("\n\n")
}

/// What is inside a code fence that holds the whole text.
fn without_fence(text: &str) -> Option<&str> {
    let (_language, body) = text.strip_prefix("```")?.split_once('\n')?;
    Some(js::trim(body.strip_suffix("```")?))
}

/// What is inside quotes around the whole text, when they are its only two.
fn without_quotes(text: &str) -> Option<&str> {
    let quote = text
        .chars()
        .next()
        .filter(|first| "\"'`".contains(*first))?;
    let inner = text.strip_prefix(quote)?.strip_suffix(quote)?;
    (!inner.contains(quote)).then(|| js::trim(inner))
}

/// `cleanDraft(reply)`: the text itself, without the fence or the quotes an agent may put around it.
#[must_use]
pub fn clean_draft(reply: &str) -> String {
    let text = js::trim(reply);
    let text = without_fence(text).unwrap_or(text);
    without_quotes(text).unwrap_or(text).to_owned()
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::*;

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Recorded {
        kind: GitDraftKind,
        /// The text and how often it repeats, because a long diff would fill the recording.
        diff: (String, usize),
        recent_subjects: Vec<String>,
        commits: (String, usize),
        task_title: Option<String>,
        task_description: Option<(String, usize)>,
    }

    #[test]
    fn builds_the_prompt_like_the_original() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "build-draft-prompt")
        {
            let recorded: Recorded = case.argument(0);
            let repeated = |(text, times): (String, usize)| text.repeat(times);
            let prompt = build_draft_prompt(&DraftPromptInput {
                kind: recorded.kind,
                diff: repeated(recorded.diff),
                recent_subjects: recorded.recent_subjects,
                commits: repeated(recorded.commits),
                task_title: recorded.task_title,
                task_description: recorded.task_description.map(repeated),
            });
            case.assert_returns(&prompt);
        }
    }

    #[test]
    fn cleans_like_the_original() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "clean-draft") {
            case.assert_returns(&clean_draft(&case.argument::<String>(0)));
        }
    }
}
