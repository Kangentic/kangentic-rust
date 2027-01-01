//! `background-sessions.ts`: the sessions Claude runs outside a terminal (`/bg`, `claude --bg`).
//!
//! `/bg` in a task's terminal moves the conversation into one, under a new id, and it goes on when the terminal ends.
//! The old conversation then ends with a `continued-in` record that has the new id. `/fork`, which makes a copy
//! beside the conversation, writes no such record.
//!
//! The functions that read conversations have no error. What cannot be read counts as not there, as in the original.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use kangentic_agent_common::agent::agent_session_id::is_plausible_agent_session_id;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, place_from_stored};
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_launch::conversation::{
    RankedEntry, list_most_recent_files, parse_jsonl_records, read_head_bytes, read_tail_bytes,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::StoredCliTarget;
use serde_json::Value;
use tokio::time::{Instant, sleep};

use crate::Machine;
use crate::json::{self, Record};

use crate::claude::launch::cli_run::{ClaudeCli, ClaudeCliError};
use crate::claude::transcript::transcript_locator::{
    ClaudeTranscriptLocator, ClaudeTranscriptQuery,
};

const LIST_TIMEOUT: Duration = Duration::from_secs(5);
const STOP_TIMEOUT: Duration = Duration::from_secs(10);
/// All one stop may take, so a Claude that does not answer holds up a resume no longer.
const STOP_BUDGET: Duration = Duration::from_secs(10);
const STOP_SETTLE_POLL: Duration = Duration::from_millis(250);

/// How much of a conversation's start is read to tell whether it has a turn.
pub const TURN_SCAN_HEAD_BYTES: u64 = 64 * 1024;
const CONTINUED_IN_TAIL_BYTES: u64 = 16 * 1024;
/// How many conversations of a folder are asked whether they went on in another.
const PREDECESSOR_CANDIDATES: usize = 50;
/// How many moves are followed, back or forth.
const MAX_MOVE_HOPS: usize = 4;

#[derive(Debug, thiserror::Error)]
enum ListError {
    #[error(transparent)]
    Cli(#[from] ClaudeCliError),
    #[error("claude agents --json did not print JSON")]
    NotJson,
    #[error("claude agents --json did not print a list")]
    NotAList,
}

#[derive(Debug)]
struct BackgroundSession {
    id: String,
    session_id: String,
    is_alive: bool,
}

/// The only id that goes to `claude stop`. It starts with a letter or a digit, so it is never read as a flag.
fn is_stoppable_id(id: &str) -> bool {
    let is_part = |letter: char| letter.is_ascii_alphanumeric() || letter == '_' || letter == '-';
    id.len() <= 64
        && id.starts_with(|first: char| first.is_ascii_alphanumeric())
        && id.chars().all(is_part)
}

fn background_session_of(item: &Value) -> Option<BackgroundSession> {
    let item = item.as_object()?;
    // An interactive session is a terminal, such as the task's own.
    if json::text(item, "kind") != Some("background") {
        return None;
    }
    Some(BackgroundSession {
        id: json::text(item, "id")?.to_owned(),
        session_id: json::text(item, "sessionId")?.to_owned(),
        // Claude names the process only while it runs.
        is_alive: item.get("pid").is_some_and(Value::is_number),
    })
}

/// `stopClaudeBackgroundSession(options)`: how to reach the Claude that holds the conversation.
#[derive(Debug, Clone, Copy)]
pub struct StopBackgroundSession<'a> {
    pub agent_session_id: &'a str,
    pub cli_path: &'a str,
    /// The home of the account. Claude lists only the sessions of the home it runs in.
    pub env: Option<&'a Environment>,
}

impl StopBackgroundSession<'_> {
    async fn list(
        &self,
        cli: &ClaudeCli,
        timeout: Duration,
    ) -> Result<Vec<BackgroundSession>, ListError> {
        let printed = cli
            .run(self.cli_path, &["agents", "--json"], timeout, self.env)
            .await?;
        match json::parse(&printed).ok_or(ListError::NotJson)? {
            Value::Array(items) => Ok(items.iter().filter_map(background_session_of).collect()),
            _ => Err(ListError::NotAList),
        }
    }

    /// Stops every live session that holds the conversation, and waits until Claude lists it no more. The list has the
    /// sessions of every project, so only the whole id counts.
    ///
    /// `true` once a stop ran, even when nothing shows that the session ended. `false` when none held the
    /// conversation, or no stop ran.
    pub async fn stop(&self, cli: &ClaudeCli) -> bool {
        let mut stop_ran = false;
        let conversation = js::first_units(self.agent_session_id, 8);
        match self.stop_within_budget(cli, &mut stop_ran).await {
            Ok(()) => {}
            Err(error) => {
                let reason = error.to_string();
                let reason = reason.split('\n').next().unwrap_or_default();
                if stop_ran {
                    tracing::warn!(
                        "[claude] stopped a background session for {conversation} but could not confirm it ended: {reason}"
                    );
                } else {
                    tracing::warn!(
                        "[claude] could not stop a background session for {conversation}: {reason}"
                    );
                }
            }
        }
        stop_ran
    }

    async fn stop_within_budget(
        &self,
        cli: &ClaudeCli,
        stop_ran: &mut bool,
    ) -> Result<(), ListError> {
        let conversation = js::first_units(self.agent_session_id, 8);
        let deadline = Instant::now() + STOP_BUDGET;
        let within = |most: Duration| {
            let left = deadline.saturating_duration_since(Instant::now());
            most.min(left).max(Duration::from_millis(1))
        };
        let mut holding = self.list(cli, within(LIST_TIMEOUT)).await?;
        holding.retain(|session| {
            session.is_alive
                && session.session_id == self.agent_session_id
                && is_stoppable_id(&session.id)
        });
        if holding.is_empty() {
            return Ok(());
        }
        for session in &holding {
            cli.run(
                self.cli_path,
                &["stop", &session.id],
                within(STOP_TIMEOUT),
                self.env,
            )
            .await?;
            *stop_ran = true;
            tracing::info!(
                "[claude] stopped background session {} holding conversation {conversation}",
                session.id
            );
        }
        while Instant::now() < deadline {
            let listed = self.list(cli, within(LIST_TIMEOUT)).await?;
            let is_stopped = |id: &str| holding.iter().any(|session| session.id == id);
            if !listed
                .iter()
                .any(|session| session.is_alive && is_stopped(&session.id))
            {
                return Ok(());
            }
            sleep(STOP_SETTLE_POLL).await;
        }
        tracing::warn!(
            "[claude] no listing showed the background session for {conversation} gone within the stop's {} ms",
            STOP_BUDGET.as_millis()
        );
        Ok(())
    }
}

fn is_message(record: &Record) -> bool {
    matches!(json::text(record, "type"), Some("user" | "assistant"))
}

/// Whether these records have a message, which is what makes them a conversation.
#[must_use]
pub fn records_hold_a_message(jsonl: &str) -> bool {
    parse_jsonl_records(jsonl, false).iter().any(is_message)
}

fn holds_a_turn(machine: &Machine, path: &str) -> bool {
    let head = read_head_bytes(&*machine.disk, path, TURN_SCAN_HEAD_BYTES);
    // Without a turn there are only a title and a name. So much more has one, even when its first record is too long
    // to be read whole.
    head.len() as u64 >= TURN_SCAN_HEAD_BYTES || records_hold_a_message(&head)
}

fn last_records(machine: &Machine, path: &str) -> Vec<Record> {
    parse_jsonl_records(
        &read_tail_bytes(&*machine.disk, path, CONTINUED_IN_TAIL_BYTES),
        false,
    )
}

/// The id in a `continued-in` record.
fn successor_in(record: &Record) -> Option<&str> {
    json::text(record, "continuedInSessionId")
        .filter(|_| json::text(record, "type") == Some("continued-in"))
}

fn continues_in(machine: &Machine, path: &str, agent_session_id: &str) -> bool {
    let records = last_records(machine, path);
    records
        .iter()
        .any(|record| successor_in(record) == Some(agent_session_id))
}

/// The session the conversation in this file moved on to. A turn after the move means that somebody took the old
/// conversation up again. `/bg` itself writes other records after it.
fn continued_in_of(machine: &Machine, path: &str) -> Option<String> {
    let records = last_records(machine, path);
    let decides =
        |record: &&Record| is_message(record) || json::text(record, "type") == Some("continued-in");
    let last = records.iter().rev().find(decides)?;
    successor_in(last)
        .filter(|id| is_plausible_agent_session_id(id))
        .map(str::to_owned)
}

/// The newest conversations of each folder, listed once for a whole search.
struct Folders<'a> {
    machine: &'a Machine,
    listed: HashMap<String, Vec<RankedEntry>>,
}

impl<'a> Folders<'a> {
    fn of(machine: &'a Machine) -> Self {
        Self {
            machine,
            listed: HashMap::new(),
        }
    }

    /// The conversation in the same folder that went on in this one.
    fn continued_from(&mut self, path: &str, agent_session_id: &str) -> Option<String> {
        let (machine, platform) = (self.machine, self.machine.platform);
        let folder = platform.dirname(path);
        let listed = self.listed.entry(folder.clone()).or_insert_with(|| {
            let is_wanted = |name: &str| name.ends_with(".jsonl");
            // One more, because the conversation's own file does not count.
            let most = PREDECESSOR_CANDIDATES + 1;
            list_most_recent_files(&*machine.disk, platform, &folder, is_wanted, most)
        });
        let own_name = platform.basename(path);
        listed
            .iter()
            .map(|entry| entry.full_path.as_str())
            .filter(|candidate| platform.basename(candidate) != own_name)
            .take(PREDECESSOR_CANDIDATES)
            .find(|candidate| continues_in(machine, candidate, agent_session_id))
            .map(|candidate| platform.basename_without(candidate, ".jsonl").to_owned())
    }
}

fn resolve(
    locator: &ClaudeTranscriptLocator,
    id: &str,
    cwd: &str,
    place: Option<&CliPlace>,
) -> String {
    locator.resolve(&ClaudeTranscriptQuery::new(id, cwd).in_place(place.cloned()))
}

/// The background session that `/bg` moved this conversation into, or `None`. From files alone, so the session may
/// have ended.
///
/// Either the conversation's file says where it went on, over up to four moves, or another one says that it went on in
/// this one. The file of the background session need not be there: Claude writes it late, or never.
#[must_use]
pub fn claude_background_session_of(
    locator: &ClaudeTranscriptLocator,
    agent_session_id: &str,
    cwd: &str,
    place: Option<&CliPlace>,
) -> Option<String> {
    let machine = locator.machine();
    let own_path = resolve(locator, agent_session_id, cwd, place);
    let mut path = own_path.clone();
    let mut followed = HashSet::from([agent_session_id.to_owned()]);
    let mut holder = None;
    for _ in 0..MAX_MOVE_HOPS {
        let Some(next) =
            continued_in_of(machine, &path).filter(|next| followed.insert(next.clone()))
        else {
            break;
        };
        path = resolve(locator, &next, cwd, place);
        holder = Some(next);
    }
    holder.or_else(|| {
        let came_from = Folders::of(machine).continued_from(&own_path, agent_session_id);
        came_from.map(|_| agent_session_id.to_owned())
    })
}

/// Whether the conversation in a terminal moved into this background session. Claude's hook is the same for a copy
/// that `/fork` made.
#[must_use]
pub fn claude_confirms_background_move(
    locator: &ClaudeTranscriptLocator,
    cwd: &str,
    from_agent_session_id: &str,
    to_agent_session_id: &str,
    cli_target: Option<&StoredCliTarget>,
    transcript_path: Option<&str>,
) -> bool {
    let query = ClaudeTranscriptQuery::new(from_agent_session_id, cwd)
        .in_place(cli_target.and_then(place_from_stored))
        .reported(transcript_path.map(str::to_owned));
    let path = locator.find(&query);
    path.is_some_and(|path| continues_in(locator.machine(), &path, to_agent_session_id))
}

/// The id that a `--resume` finds the conversation by. A background session without a turn has only a title in its file,
/// and Claude finds the conversation by the id it had before.
#[must_use]
pub fn resolve_claude_resumable_session_id(
    locator: &ClaudeTranscriptLocator,
    agent_session_id: &str,
    cwd: &str,
    place: Option<&CliPlace>,
) -> String {
    let machine = locator.machine();
    let mut folders = Folders::of(machine);
    let mut resumable = agent_session_id.to_owned();
    for _ in 0..MAX_MOVE_HOPS {
        let path = resolve(locator, &resumable, cwd, place);
        if holds_a_turn(machine, &path) {
            break;
        }
        let Some(predecessor) = folders.continued_from(&path, &resumable) else {
            break;
        };
        resumable = predecessor;
    }
    resumable
}
