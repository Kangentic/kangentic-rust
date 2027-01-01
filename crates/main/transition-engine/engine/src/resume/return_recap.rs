//! What a task's conversation is told when it comes back from columns that had conversations of their own.

use std::time::Duration;

use futures_util::future::{Either, LocalBoxFuture, ready, select, try_join, try_join_all};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ChokepointDetails, ChokepointReporter};
use kangentic_db_repositories::IsolatedRunRecord;
use kangentic_git_core::worktree::worktree_head::CommitsSince;
use kangentic_shared_domain::js;
use kangentic_shared_types::SessionRecord;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio::sync::oneshot;

use crate::main_thread::MainThread;

/// How many commits it names.
pub const RETURN_RECAP_COMMIT_LIMIT: u32 = 20;
/// How long the read of one session's last reply may take.
pub const RETURN_RECAP_REPLY_TIMEOUT: Duration = Duration::from_secs(2);
/// How long all its reads may take.
pub const RETURN_RECAP_BUDGET: Duration = Duration::from_secs(3);
/// How long the agent has to answer it.
pub const RETURN_RECAP_TURN_WAIT: Duration = Duration::from_mins(20);

const REPLY_LENGTH: usize = 1_500;
/// A reply is cut at a line or a word when that keeps more than this.
const SHORTEST_CUT: usize = 900;
const REPLY_SESSIONS: usize = 3;
const UNNAMED_COLUMN: &str = "another column";

pub trait ReturnRecapSources {
    fn commits_since(
        &self,
        cwd: &str,
        from_sha: &str,
        limit: u32,
    ) -> LocalBoxFuture<'static, Result<Option<CommitsSince>, Caught>>;

    /// The last reply of a session's agent.
    fn final_reply(
        &self,
        run: &IsolatedRunRecord,
    ) -> LocalBoxFuture<'static, Result<Option<String>, Caught>>;

    fn column_name(&self, swimlane_id: &str) -> Option<String>;
}

/// The last thing an agent said in a column.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColumnReply {
    pub column: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReturnRecapFacts {
    pub columns: Vec<String>,
    /// `None` when they could not be read.
    pub commits: Option<CommitsSince>,
    pub replies: Vec<ColumnReply>,
}

/// When the task's own conversation was last at work.
#[must_use]
pub fn main_conversation_left_at(record: &SessionRecord) -> &str {
    let left_at = record
        .suspended_at
        .as_deref()
        .or(record.exited_at.as_deref());
    left_at.unwrap_or(&record.started_at)
}

/// What happened in the columns the task was in. `None` when that is nothing worth telling.
///
/// # Errors
/// When a read fails.
pub async fn gather_return_recap(
    cwd: &str,
    isolated_runs: &[IsolatedRunRecord],
    include_replies: bool,
    sources: &dyn ReturnRecapSources,
) -> Result<Option<ReturnRecapFacts>, Caught> {
    if isolated_runs.is_empty() {
        return Ok(None);
    }
    let name_of = |run: &IsolatedRunRecord| {
        let swimlane_id = run
            .isolated_swimlane_id
            .as_deref()
            .filter(|id| !id.is_empty());
        swimlane_id
            .and_then(|id| sources.column_name(id))
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| UNNAMED_COLUMN.to_owned())
    };
    let mut columns: Vec<String> = Vec::new();
    for name in isolated_runs.iter().map(name_of) {
        if !columns.contains(&name) {
            columns.push(name);
        }
    }
    let first_head = isolated_runs
        .iter()
        .find_map(|run| run.start_head_sha.as_deref().filter(|sha| !sha.is_empty()));
    let commits = match first_head {
        Some(sha) => sources.commits_since(cwd, sha, RETURN_RECAP_COMMIT_LIMIT),
        None => Box::pin(ready(Ok(None))),
    };
    let last_runs = &isolated_runs[isolated_runs.len().saturating_sub(REPLY_SESSIONS)..];
    let replies = last_runs.iter().filter(|_| include_replies).map(|run| {
        let reply = sources.final_reply(run);
        async move {
            let reply = reply.await?.unwrap_or_default();
            let text = js::trim(&reply);
            Ok((!text.is_empty()).then(|| ColumnReply {
                column: name_of(run),
                text: cut_reply(text),
            }))
        }
    });
    let (commits, replies) = try_join(commits, try_join_all(replies)).await?;
    let replies: Vec<ColumnReply> = replies.into_iter().flatten().collect();
    if commits
        .as_ref()
        .is_none_or(|commits| total_of(commits) == 0)
        && replies.is_empty()
    {
        return Ok(None);
    }
    Ok(Some(ReturnRecapFacts {
        columns,
        commits,
        replies,
    }))
}

fn total_of(commits: &CommitsSince) -> u64 {
    commits.commits.len() as u64 + commits.omitted
}

/// Where the recap goes, seen from what the agent is asked next.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ReturnRecapOpening {
    /// Above the next message.
    Prefix,
    /// On its own, because a slash command has to stand alone.
    BeforeCommand,
    /// On its own, because nothing follows.
    Acknowledge,
}

/// `lead` is the message that comes next.
#[must_use]
pub fn return_recap_opening_for(
    lead: Option<&str>,
    has_held_messages: bool,
    is_slash_command: impl FnOnce(&str) -> bool,
) -> ReturnRecapOpening {
    match lead.filter(|lead| !js::trim(lead).is_empty()) {
        None if has_held_messages => ReturnRecapOpening::Prefix,
        None => ReturnRecapOpening::Acknowledge,
        Some(lead) if is_slash_command(lead) => ReturnRecapOpening::BeforeCommand,
        Some(_) => ReturnRecapOpening::Prefix,
    }
}

#[must_use]
pub fn format_return_recap(facts: &ReturnRecapFacts, opening: ReturnRecapOpening) -> String {
    let mut lines = vec![format!(
        "While this conversation was away, the task ran in {} in a conversation of its own, which you have not seen.",
        join_names(&facts.columns)
    )];
    if let Some(commits) = &facts.commits {
        match total_of(commits) {
            0 => lines.push(format!(
                "It made no commits. The branch is still at {}.",
                commits.head
            )),
            total => {
                let heading = if total == 1 {
                    "It made this commit on the branch:"
                } else {
                    "It made these commits on the branch, oldest first:"
                };
                lines.push(heading.to_owned());
                if commits.omitted > 0 {
                    let are = if commits.omitted == 1 {
                        "commit is"
                    } else {
                        "commits are"
                    };
                    lines.push(format!("({} earlier {are} not listed.)", commits.omitted));
                }
                lines.extend(commits.commits.iter().map(|commit| {
                    let line = format!("- {} {}", commit.sha, commit.subject);
                    js::trim_end(&line).to_owned()
                }));
                lines.push(format!("The branch is now at {}.", commits.head));
            }
        }
    }
    for reply in &facts.replies {
        lines.extend([
            String::new(),
            format!("{} ended on this message:", reply.column),
            reply.text.clone(),
        ]);
    }
    let request = match opening {
        ReturnRecapOpening::Prefix => None,
        ReturnRecapOpening::BeforeCommand => Some(
            "Reply with one line saying you have read this. The next instruction follows once you do.",
        ),
        ReturnRecapOpening::Acknowledge => Some(
            "Reply with one line saying you have read this, then wait for the next instruction.",
        ),
    };
    if let Some(request) = request {
        lines.extend([String::new(), request.to_owned()]);
    }
    lines.join("\n")
}

fn join_names(names: &[String]) -> String {
    match names {
        [] => UNNAMED_COLUMN.to_owned(),
        [name] => name.clone(),
        [names @ .., last] => format!("{} and {last}", names.join(", ")),
    }
}

fn cut_reply(text: &str) -> String {
    if js::length(text) <= REPLY_LENGTH {
        return text.to_owned();
    }
    let cut = js::first_units(text, REPLY_LENGTH);
    let at_break = cut
        .rfind(['\n', ' '])
        .map(|index| &cut[..index])
        .filter(|shorter| js::length(shorter) > SHORTEST_CUT);
    format!("{}...", js::trim_end(at_break.unwrap_or(cut)))
}

/// Waits for `work`, and gives `fallback` when it fails or takes too long. Work that takes too long goes on,
/// so that its failure is still reported.
pub async fn within_budget<Value: 'static>(
    main: &MainThread,
    reporter: &Arc<ChokepointReporter>,
    work: LocalBoxFuture<'static, Result<Value, Caught>>,
    budget: Duration,
    fallback: Value,
) -> Value {
    let ran_out = main.sleep(budget);
    let (answer, answered) = oneshot::channel();
    let reporter = Arc::clone(reporter);
    main.run(async move {
        match work.await {
            // Nobody waits any more when this fails.
            Ok(value) => drop(answer.send(value)),
            Err(error) => {
                let tags = [("area", "agent_spawn"), ("step", "return_recap")];
                let details = ChokepointDetails {
                    tags: tags
                        .map(|(name, value)| (name.to_owned(), value.to_owned()))
                        .into(),
                    ..ChokepointDetails::default()
                };
                reporter.report(&error, details);
            }
        }
    });
    match select(answered, Box::pin(ran_out)).await {
        Either::Left((Ok(value), _)) => value,
        Either::Left((Err(_), _)) | Either::Right(_) => fallback,
    }
}
