//! Which conversation a resume opens, when the agent moved on from the one its record names: to a new one, or
//! into a background session of the agent's own.

use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::agent::agent_session_id::is_plausible_agent_session_id;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, to_stored_cli_target};
use kangentic_agent_launch::conversation::session_start_of_line;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_shared_types::{SessionStartReport, StoredCliTarget};
use tokio::sync::OnceCell;

use crate::agent::{Agent, BackgroundMove, StatusFile};
use crate::project_rows::{ProjectRows, caught};
use crate::sessions::session_disk::SessionDisk;
use crate::{given, short};

/// Where the original's line reader ends a line. A hook's text that holds one of the last two is cut there, and
/// the hook is lost, as in the original.
const LINE_ENDS: [char; 4] = ['\n', '\r', '\u{2028}', '\u{2029}'];

/// A record whose conversation may have moved into a background session.
#[derive(Clone, Copy)]
pub struct RecordedConversation<'a> {
    pub agent: &'a dyn Agent,
    pub disk: &'a SessionDisk,
    pub project_path: &'a str,
    pub record_id: &'a str,
    pub agent_session_id: &'a str,
    pub cwd: Option<&'a str>,
    pub cli_target: Option<&'a StoredCliTarget>,
}

/// The session starts in one record's events file, which is read once and only when asked for.
struct SessionStarts<'a> {
    agent: &'a dyn Agent,
    disk: &'a SessionDisk,
    project_path: &'a str,
    record_id: &'a str,
    read: OnceCell<Vec<SessionStartReport>>,
}

impl<'a> SessionStarts<'a> {
    fn of(
        agent: &'a dyn Agent,
        disk: &'a SessionDisk,
        project_path: &'a str,
        record_id: &'a str,
    ) -> Self {
        Self {
            agent,
            disk,
            project_path,
            record_id,
            read: OnceCell::new(),
        }
    }

    async fn get(&self) -> &[SessionStartReport] {
        self.read.get_or_init(|| self.read_file()).await
    }

    async fn read_file(&self) -> Vec<SessionStartReport> {
        let Some(status_file) = session_starts_of(self.agent) else {
            return Vec::new();
        };
        let paths = self.disk.output_paths(self.project_path, self.record_id);
        let events = self.disk.read_text(paths.events_output_path).await;
        let events = events.unwrap_or_default();
        let parse =
            |line| session_start_of_line(line, |context| status_file.parse_session_start(context));
        events.split(LINE_ENDS).filter_map(parse).collect()
    }
}

/// The status file of an agent whose session starts can be read.
fn session_starts_of(agent: &dyn Agent) -> Option<&dyn StatusFile> {
    agent
        .status_file()
        .filter(|file| file.reads_session_starts())
}

/// The background session that holds a record's conversation now, by its conversation's id.
///
/// # Errors
/// When the agent cannot say whether the conversation moved.
pub async fn background_session_holding_conversation(
    conversation: RecordedConversation<'_>,
) -> Result<Option<String>, Caught> {
    let starts = SessionStarts::of(
        conversation.agent,
        conversation.disk,
        conversation.project_path,
        conversation.record_id,
    );
    held_in_background(conversation, &starts).await
}

async fn held_in_background(
    conversation: RecordedConversation<'_>,
    starts: &SessionStarts<'_>,
) -> Result<Option<String>, Caught> {
    let agent = conversation.agent;
    let Some(status_file) = session_starts_of(agent).filter(|_| agent.stops_background_sessions())
    else {
        return Ok(None);
    };
    let mut background_ids: Vec<&str> = Vec::new();
    for start in starts.get().await {
        let id = start.agent_session_id.as_str();
        if start.in_background_session
            && is_plausible_agent_session_id(id)
            && !background_ids.contains(&id)
        {
            background_ids.push(id);
        }
    }
    let stored = conversation.agent_session_id;
    if background_ids.contains(&stored) {
        return Ok(Some(stored.to_owned()));
    }
    let Some(cwd) = given(conversation.cwd) else {
        return Ok(None);
    };
    for background_id in background_ids.into_iter().rev() {
        let confirmed = status_file.confirms_background_move(BackgroundMove {
            cwd,
            from_agent_session_id: stored,
            to_agent_session_id: background_id,
            cli_target: conversation.cli_target,
        });
        let Some(confirmed) = confirmed else {
            return Ok(None);
        };
        if confirmed.await? {
            return Ok(Some(background_id.to_owned()));
        }
    }
    Ok(None)
}

/// `stopBackgroundSessionOnAccount(adapter, { agentSessionId, cliPath })`: ends the background session of a
/// conversation, on the account it ran on. Answers whether one was stopped.
pub type StopBackgroundSession =
    dyn Fn(&str, &str) -> LocalBoxFuture<'static, Result<bool, Caught>>;

/// A resume that is about to start.
#[derive(Clone, Copy)]
pub struct ResumeTarget<'a> {
    pub agent: &'a dyn Agent,
    pub disk: &'a SessionDisk,
    pub record_id: Option<&'a str>,
    pub stored_agent_session_id: Option<&'a str>,
    pub cwd: Option<&'a str>,
    pub project_path: Option<&'a str>,
    /// Where a record that is wrong is put right.
    pub rows: Option<&'a Rc<dyn ProjectRows>>,
    /// Where the agent's CLI runs, when that is not this computer.
    pub place: Option<&'a CliPlace>,
    /// Without it no background session is stopped.
    pub cli_path: Option<&'a str>,
    pub stop_background_session: &'a StopBackgroundSession,
}

impl ResumeTarget<'_> {
    fn follow(&self, record_id: &str, agent_session_id: &str) -> Result<(), Caught> {
        let Some(rows) = self.rows else {
            return Ok(());
        };
        rows.sessions(|sessions| sessions.update_agent_session_id(record_id, agent_session_id))
            .map_err(|error| caught(&error))
    }
}

/// The conversation to resume. It is the stored one when nothing better is proven, or when a step fails.
pub async fn reconcile_resume_agent_session_id(target: ResumeTarget<'_>) -> Option<String> {
    let stored = target.stored_agent_session_id?;
    let record = given(target.project_path).zip(given(target.record_id));
    let Some((project_path, record_id)) = record.filter(|_| !stored.is_empty()) else {
        return Some(stored.to_owned());
    };
    let starts = SessionStarts::of(target.agent, target.disk, project_path, record_id);
    let reported = match given(target.cwd) {
        Some(cwd) => reported_id(&target, &starts, stored, cwd).await,
        None => Ok(None),
    };
    let reported = reported.unwrap_or_else(|error| {
        tracing::warn!(
            "[SESSION_LIFECYCLE] Resume-time reconcile failed for record {}: {error}",
            short(record_id)
        );
        None
    });
    let reconciled = reported.unwrap_or_else(|| stored.to_owned());
    match settled_target(&target, &starts, &reconciled).await {
        Ok(settled) => Some(settled),
        Err(error) => {
            tracing::warn!(
                "[SESSION_LIFECYCLE] Resume target check failed for {}: {error}",
                short(&reconciled)
            );
            Some(reconciled)
        }
    }
}

/// The conversation the agent's status file names, when it is another one that the agent moved to.
async fn reported_id(
    target: &ResumeTarget<'_>,
    starts: &SessionStarts<'_>,
    stored: &str,
    cwd: &str,
) -> Result<Option<String>, Caught> {
    let record_id = starts.record_id;
    let Some(status_file) = target.agent.status_file() else {
        return Ok(None);
    };
    let paths = target.disk.output_paths(starts.project_path, record_id);
    let Some(status) = target.disk.read_text(paths.status_output_path).await else {
        return Ok(None);
    };
    let Some(usage) = status_file.parse_status(&status) else {
        return Ok(None);
    };
    let is_another = |id: &String| id != stored && is_plausible_agent_session_id(id);
    let Some(reported) = usage.session_id.filter(is_another) else {
        return Ok(None);
    };
    if status_file.reads_session_starts() {
        let mut starts = starts.get().await.iter();
        let moved =
            starts.find(|start| start.moves_conversation && start.agent_session_id == reported);
        let Some(moved) = moved else {
            tracing::info!(
                "[SESSION_LIFECYCLE] Resume-time reconcile: record {}'s status file last reported {}, but no SessionStart moved the conversation there. Keeping the stored id.",
                short(record_id),
                short(&reported)
            );
            return Ok(None);
        };
        let cli_target = target.place.map(to_stored_cli_target);
        let to_background = BackgroundMove {
            cwd,
            from_agent_session_id: stored,
            to_agent_session_id: &reported,
            cli_target: cli_target.as_ref(),
        };
        if moved.in_background_session
            && let Some(confirmed) = status_file.confirms_background_move(to_background)
            && !confirmed.await?
        {
            tracing::info!(
                "[SESSION_LIFECYCLE] Resume-time reconcile: record {}'s status file last reported {}, a background copy of the conversation. Keeping the stored id.",
                short(record_id),
                short(&reported)
            );
            return Ok(None);
        }
    }
    let transcript_path = usage.transcript_path.as_deref();
    let located = target
        .agent
        .locate_session_history_file(&reported, cwd, target.place, transcript_path)
        .await?;
    if given(located.as_deref()).is_none() {
        return Ok(None);
    }
    tracing::info!(
        "[SESSION_LIFECYCLE] Resume-time reconcile: record {} stored agent_session_id={} but its status file last reported {} (mid-session fork, e.g. /clear). Resuming the reported id.",
        short(record_id),
        short(stored),
        short(&reported)
    );
    target.follow(record_id, &reported)?;
    Ok(Some(reported))
}

/// The conversation a resume can open. One that went into a background session is stopped there first.
async fn settled_target(
    target: &ResumeTarget<'_>,
    starts: &SessionStarts<'_>,
    agent_session_id: &str,
) -> Result<String, Caught> {
    let agent = target.agent;
    let record_id = starts.record_id;
    let cli_target = target.place.map(to_stored_cli_target);
    let conversation = RecordedConversation {
        agent,
        disk: target.disk,
        project_path: starts.project_path,
        record_id,
        agent_session_id,
        cwd: target.cwd,
        cli_target: cli_target.as_ref(),
    };
    let Some(background_id) = held_in_background(conversation, starts).await? else {
        return Ok(agent_session_id.to_owned());
    };
    // A background session is only looked for when the agent can stop one.
    if let Some(cli_path) = given(target.cli_path)
        && !(target.stop_background_session)(&background_id, cli_path).await?
    {
        tracing::info!(
            "[SESSION_LIFECYCLE] Resume target: no background session holding {} was stopped. Resuming it anyway.",
            short(&background_id)
        );
    }
    let mut resumable = background_id.clone();
    if let Some(cwd) = given(target.cwd)
        && let Some(resolving) =
            agent.resolve_resumable_session_id(&background_id, cwd, target.place)
    {
        let resolved = resolving.await?;
        if resolved != background_id && is_plausible_agent_session_id(&resolved) {
            tracing::info!(
                "[SESSION_LIFECYCLE] Resume target: {} moved into a background session and took no turn there, so it resumes as {}, the conversation it continued.",
                short(&background_id),
                short(&resolved)
            );
            resumable = resolved;
        }
    }
    if background_id != agent_session_id {
        tracing::info!(
            "[SESSION_LIFECYCLE] Resume target: record {} stored {}, which moved into the background session {}. Following the move.",
            short(record_id),
            short(agent_session_id),
            short(&background_id)
        );
        target.follow(record_id, &background_id)?;
    }
    Ok(resumable)
}
