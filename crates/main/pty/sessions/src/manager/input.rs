//! What is written to a terminal, and what that says of its session.

use std::any::Any;
use std::collections::HashSet;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use jiff::tz::TimeZone;
use kangentic_activity_tracking::local_time::{iso_text, parse_date};
use kangentic_activity_tracking::{ActivitySource, OpenWork};
use kangentic_agent_common::agent::cli::cli_target::{host_path_for_target, place_from_stored};
use kangentic_pty_host::protocol::{HostCommand, WriteOrigin};
use kangentic_pty_lifecycle::lifecycle::quoted_session_ids::quoted_id_tokens;
use kangentic_pty_lifecycle::lifecycle::session_id_manager::SessionIdStrategy;
use kangentic_shared_domain::activity_engine::is_active;
use kangentic_shared_domain::sessions::is_command_terminal_session;
use kangentic_shared_types::{
    ActivityState, ActivityStatsSnapshot, Number, SessionStatus, SessionUsage, StartBlockedReason,
    StoredCliTarget,
};
use regex::Regex;

use super::SessionManager;
use crate::events::{Events, ManagerEvent};
use crate::registry::ManagedSession;
use crate::reports::launch::facts::launch_owes_agent_sign;
use crate::typing::TypingSessions;
use crate::typing::safe_point::SafePointReader;

const CLAIMED_AGENT_SESSION_ID_LIMIT: usize = 512;

/// Where an account keeps its files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccountHome {
    /// The agent's own default folder.
    Default,
    At(String),
    /// Nobody can say.
    Unknown,
}

impl AccountHome {
    #[must_use]
    pub fn into_path(self) -> Option<String> {
        match self {
            Self::At(path) => Some(path),
            Self::Default | Self::Unknown => None,
        }
    }
}

/// Notes whose conversation this is. The oldest note goes when there are too many.
fn claim(claimed: &mut IndexMap<String, String>, agent_session_id: &str, session_id: &str) {
    claimed.shift_remove(agent_session_id);
    claimed.insert(agent_session_id.to_owned(), session_id.to_owned());
    while claimed.len() > CLAIMED_AGENT_SESSION_ID_LIMIT {
        claimed.shift_remove_index(0);
    }
}

fn is_set(text: Option<&String>) -> bool {
    text.is_some_and(|text| !text.is_empty())
}

impl SessionManager {
    #[must_use]
    pub fn is_writable(&self, session_id: &str) -> bool {
        let session = self.registry.get(session_id);
        !self.is_hidden(session_id) && session.is_some_and(|session| session.pty.borrow().is_some())
    }

    /// `write(sessionId, data, origin)`: behind everything else that waits to be written.
    pub fn write(&self, session_id: &str, data: &str, origin: WriteOrigin) {
        let Some(session) = self.registry.get(session_id) else {
            return;
        };
        let pty_id = session.pty.borrow().as_ref().map(|pty| pty.pty_id());
        if let Some(pty_id) = pty_id.filter(|_| !data.is_empty()) {
            if origin == WriteOrigin::System {
                self.note_sent_text(session_id, data);
            }
            self.post(HostCommand::EnqueueWrite {
                pty_id: pty_id.0,
                data: data.to_owned(),
                origin,
                quoted_session_ids: session.unposted_quoted_session_ids.take(),
            });
        }
    }

    /// `noteSentText(sessionId, text)`: text Kangentic is about to type into an agent whose id is not known yet. The
    /// terminal shows it again, so an id in it must not be read back as the agent's own.
    ///
    /// [`Self::write`] calls this for the app's own text. Whoever types through [`Self::write_raw`] calls it with the
    /// whole text first, because a piece can end inside an id. What a person types is left out, and the commands they
    /// send too: `/resume <id>` names the conversation the agent goes to.
    pub fn note_sent_text(&self, session_id: &str, text: &str) {
        let Some(session) = self.registry.get(session_id) else {
            return;
        };
        let agent = session.agent.as_deref();
        let reads_output = agent
            .and_then(|agent| agent.session_id())
            .is_some_and(SessionIdStrategy::reads_output);
        if !reads_output || self.telemetry.has_agent_session_id(session_id) {
            return;
        }
        let tokens = quoted_id_tokens(text, session.agent_session_id.borrow().as_deref());
        let mut known = session.quoted_session_ids.borrow_mut();
        // A long paste can hold thousands of them.
        let seen: HashSet<&str> = known.iter().map(String::as_str).collect();
        let is_new = |token: &String| !seen.contains(token.as_str());
        let added: Vec<String> = tokens.into_iter().filter(is_new).collect();
        let mut unposted = session.unposted_quoted_session_ids.borrow_mut();
        unposted.extend_from_slice(&added);
        known.extend(added);
    }

    /// Tells the host of the ids in the command of a session that got a shell which was open before the command was
    /// known. An empty write types nothing.
    pub(super) fn post_quoted_session_ids(&self, session_id: &str) {
        if let Some(session) = self.registry.get(session_id)
            && let Some(pty) = session.pty.borrow().as_ref()
            && !session.quoted_session_ids.borrow().is_empty()
        {
            self.post(HostCommand::EnqueueWrite {
                pty_id: pty.pty_id().0,
                data: String::new(),
                origin: WriteOrigin::System,
                quoted_session_ids: session.quoted_session_ids.borrow().clone(),
            });
        }
    }

    /// `writeRaw(sessionId, data)`: at once, in one piece.
    pub fn write_raw(&self, session_id: &str, data: &str) {
        let Some(session) = self.registry.get(session_id) else {
            return;
        };
        let pty = session.pty.borrow().clone();
        let Some(pty) = pty.filter(|_| !data.is_empty()) else {
            return;
        };
        let quoted_session_ids = session.unposted_quoted_session_ids.take();
        if quoted_session_ids.is_empty() {
            pty.write(data);
            return;
        }
        self.post(HostCommand::Write {
            pty_id: pty.pty_id().0,
            data: data.to_owned(),
            quoted_session_ids,
        });
    }

    /// `drain(sessionId)`: done once everything written has reached the terminal, or it is gone.
    #[must_use]
    pub fn drain(&self, session_id: &str) -> LocalBoxFuture<'static, ()> {
        let session = self.registry.get(session_id);
        let pty_id =
            session.and_then(|session| session.pty.borrow().as_ref().map(|pty| pty.pty_id()));
        let drained = pty_id.map(|pty_id| self.parts.host.drain_writes(pty_id));
        Box::pin(async move {
            if let Some(drained) = drained {
                // A terminal that is gone has nothing left to write.
                let _ = drained.await;
            }
        })
    }

    /// `markUserInput(sessionId)`: somebody typed into the session.
    pub fn mark_user_input(&self, session_id: &str) {
        let Some(session) = self.note_user_input(session_id) else {
            return;
        };
        if is_set(session.design_agent_for.as_ref())
            && !self.telemetry.is_activity_read_from_output(session_id)
        {
            session.design_agent_messaged.set(true);
        }
    }

    /// `markUserInput(sessionId, { messageSent: true })`
    pub fn mark_user_message(&self, session_id: &str) {
        if self.note_user_input(session_id).is_some() {
            self.note_design_agent_message(session_id);
        }
    }

    fn note_user_input(&self, session_id: &str) -> Option<Rc<ManagedSession>> {
        let session = self.registry.get(session_id)?;
        if !session.has_user_input.replace(true) {
            self.session_changed(&session);
        }
        Some(session)
    }

    pub(super) fn note_design_agent_message(&self, session_id: &str) {
        let session = self.registry.get(session_id);
        let session = session.filter(|session| is_set(session.design_agent_for.as_ref()));
        if let Some(session) = session {
            session.design_agent_messaged.set(true);
            if let Some(activity) = self.telemetry.session_activity(session_id) {
                self.time_design_agent_turn(session_id, activity);
            }
        }
    }

    pub fn set_start_stalled(&self, session_id: &str, stalled: bool) {
        let session = self.registry.get(session_id);
        if let Some(session) = session.filter(|session| session.start_stalled.get() != stalled) {
            session.start_stalled.set(stalled);
            self.session_changed(&session);
        }
    }

    /// How long a Design agent works on what it was sent.
    pub(super) fn time_design_agent_turn(&self, session_id: &str, activity: ActivityState) {
        let session = self.registry.get(session_id).filter(|session| {
            is_set(session.design_agent_for.as_ref())
                && session.status.get() == SessionStatus::Running
        });
        let Some(session) = session else {
            return;
        };
        let started_at = session.design_agent_turn_started_at.borrow().clone();
        match started_at.filter(|at| !at.is_empty()) {
            None if is_active(Some(activity)) && session.design_agent_messaged.get() => {
                // An agent whose output is all there is to go by looks busy while somebody types.
                if self.prompt_drafts.borrow().contains_key(session_id)
                    && self.telemetry.is_activity_read_from_output(session_id)
                {
                    return;
                }
                *session.design_agent_turn_started_at.borrow_mut() = iso_text(self.now()).ok();
                session.design_agent_last_turn_ms.set(None);
            }
            Some(started_at) if activity == ActivityState::Idle => {
                *session.design_agent_turn_started_at.borrow_mut() = None;
                let took = self.now() - parse_date(&started_at, &TimeZone::system());
                session
                    .design_agent_last_turn_ms
                    .set(Some(Number::new(took.max(0.0))));
            }
            _ => return,
        }
        self.session_changed(&session);
    }

    /// The app itself sent the agent a message.
    pub fn mark_system_submit(&self, session_id: &str) {
        if let Some(session) = self.registry.get(session_id) {
            session.has_system_submit.set(true);
        }
    }

    /// `repointAccount(homeAccountId, toAccountId)`: an account's home signed in as another. Gives how many
    /// sessions that changed.
    pub fn repoint_account(&self, home_account_id: &str, to_account_id: &str) -> usize {
        let mut changed = 0;
        for session in self.registry.values() {
            if session.home_account_id.as_deref() != Some(home_account_id)
                || session.account_id.borrow().as_deref() == Some(to_account_id)
                || !session.is_live()
            {
                continue;
            }
            *session.account_id.borrow_mut() = Some(to_account_id.to_owned());
            changed += 1;
            self.session_changed(&session);
        }
        changed
    }

    #[must_use]
    pub fn home_account_id(&self, session_id: &str) -> Option<String> {
        self.registry.get(session_id)?.home_account_id.clone()
    }

    pub(super) fn remember_claimed_id(&self, agent_session_id: &str, session_id: &str) {
        claim(
            &mut self.claimed_agent_ids.borrow_mut(),
            agent_session_id,
            session_id,
        );
    }

    /// The conversations that belong to other sessions.
    pub(super) fn claimed_ids_besides(&self, session: &ManagedSession) -> HashSet<String> {
        let claimed = self.claimed_agent_ids.borrow();
        let of_own = |claimed_by: &String| *claimed_by == session.id;
        let mut own: HashSet<String> = claimed
            .iter()
            .filter(|(_, claimed_by)| of_own(claimed_by))
            .map(|(id, _)| id.clone())
            .collect();
        own.extend(session.agent_session_id.borrow().clone());
        let mut others: HashSet<String> = claimed
            .iter()
            .filter(|(_, claimed_by)| !of_own(claimed_by))
            .map(|(id, _)| id.clone())
            .collect();
        for other in self.registry.values() {
            if other.id != session.id {
                let id = other.agent_session_id.borrow().clone();
                others.extend(id.filter(|id| !id.is_empty()));
            }
        }
        others.retain(|id| !own.contains(id));
        others
    }

    pub(super) fn account_home_of(&self, session: &ManagedSession) -> AccountHome {
        let account_id = session.home_account_id.as_deref();
        let Some(account_id) = account_id.filter(|id| !id.is_empty()) else {
            return AccountHome::Default;
        };
        let homes = self.account_homes.borrow().clone();
        homes.map_or(AccountHome::Unknown, |home_of| home_of(account_id))
    }

    pub fn mark_start_blocked(&self, session_id: &str, reason: StartBlockedReason) {
        if let Some(session) = self.registry.get(session_id) {
            session.start_blocked_reason.set(Some(reason));
            self.session_changed(&session);
        }
    }

    /// `retireRefusedStart(sessionId)`: a start in the line that can never work.
    pub fn retire_refused_start(&self, session_id: &str) {
        let session = self.registry.get(session_id);
        let Some(session) = session.filter(|session| session.status.get() == SessionStatus::Queued)
        else {
            return;
        };
        if is_command_terminal_session(&*session) {
            self.end_command_terminal_of_gone_agent(&session, true);
            return;
        }
        session.status.set(SessionStatus::Exited);
        session.exit_code.set(Some(-1));
        self.session_changed(&session);
        self.emit(&ManagerEvent::Exit {
            session_id: session_id.to_owned(),
            exit_code: -1,
            intentional: false,
        });
    }

    /// `getPendingDraft(sessionId)`: what was typed and not sent, as the host last told.
    #[must_use]
    pub fn pending_draft(&self, session_id: &str) -> Option<String> {
        self.prompt_drafts.borrow().get(session_id).cloned()
    }

    /// Milliseconds since 1970.
    #[must_use]
    pub fn last_user_input_at(&self, session_id: &str) -> Option<f64> {
        self.last_user_input_at.borrow().get(session_id).copied()
    }

    /// `readPendingDraft(sessionId)`: asks the host.
    pub fn read_pending_draft(
        self: &Rc<Self>,
        session_id: &str,
    ) -> LocalBoxFuture<'static, Option<String>> {
        let session = self.registry.get(session_id);
        if session.is_none_or(|session| session.pty.borrow().is_none()) {
            return Box::pin(std::future::ready(self.pending_draft(session_id)));
        }
        let draft = self.parts.host.prompt_draft(session_id);
        let (manager, id) = (self.clone(), session_id.to_owned());
        Box::pin(async move { draft.await.unwrap_or_else(|_| manager.pending_draft(&id)) })
    }

    /// A path that an agent named, as this computer reaches it.
    pub(super) fn path_from_host(
        &self,
        path: &str,
        cli_target: Option<&StoredCliTarget>,
    ) -> String {
        let place = cli_target.and_then(place_from_stored);
        host_path_for_target(path, place.as_ref(), self.parts.platform)
    }

    pub(super) fn usage_on_host(&self, session_id: &str, mut usage: SessionUsage) -> SessionUsage {
        let session = self.registry.get(session_id);
        let target = session.and_then(|session| session.cli_target.clone());
        let has_place = target.as_ref().and_then(place_from_stored).is_some();
        if has_place && let Some(path) = usage.transcript_path.take() {
            let is_named = !path.is_empty();
            usage.transcript_path = Some(if is_named {
                self.path_from_host(&path, target.as_ref())
            } else {
                path
            });
        }
        usage
    }

    pub(super) fn note_session_start_transcript(
        &self,
        session_id: &str,
        agent_session_id: &str,
        transcript_path: &str,
    ) {
        let session = self.registry.get(session_id).filter(|session| {
            !session.transient
                && !is_set(session.host_id.as_ref())
                && session.agent_session_id.borrow().as_deref() == Some(agent_session_id)
        });
        let Some(session) = session else {
            return;
        };
        let path = self.path_from_host(transcript_path, session.cli_target.as_ref());
        *session.session_start_transcript.borrow_mut() =
            Some((agent_session_id.to_owned(), path.clone()));
        self.emit(&ManagerEvent::TranscriptPath {
            session_id: session_id.to_owned(),
            path,
        });
    }

    /// `automatedKeysBlocker(sessionId)`
    #[must_use]
    pub fn automated_keys_blocker(&self, session_id: &str) -> Option<String> {
        if self.permission_prompt_open(session_id) {
            return Some("a permission prompt is open".to_owned());
        }
        let session = self.registry.get(session_id);
        if session.is_some_and(|session| launch_owes_agent_sign(&session)) {
            return Some("the agent has not shown it started".to_owned());
        }
        let open_work = self.telemetry.open_work(session_id);
        let open_call = open_work.tool_calls.first()?;
        Some(format!("the {} tool call has not ended", open_call.tool))
    }

    /// `automatedKeysScreenBlocker(sessionId)`: a shell that has not started the agent, or a prompt on the screen
    /// that no hook tells of.
    #[must_use]
    pub fn automated_keys_screen_blocker(
        &self,
        session_id: &str,
    ) -> LocalBoxFuture<'static, Option<String>> {
        let has_terminal = |session: &Rc<ManagedSession>| session.pty.borrow().is_some();
        let Some(session) = self.registry.get(session_id).filter(has_terminal) else {
            return Box::pin(std::future::ready(None));
        };
        let this = self.this.clone();
        Box::pin(async move {
            let manager = this.upgrade()?;
            if manager.is_shell_without_agent(&session).await {
                return Some("the shell has not started the agent".to_owned());
            }
            if !has_terminal(&session) {
                return None;
            }
            let blocker_on = session.agent.as_ref()?.screen_blocker()?;
            let host = &manager.parts.host;
            match host.seed_frame(&session.id, false, Some(0)).await {
                Ok(screen) => blocker_on(&screen.frame),
                Err(error) => {
                    manager.report(&super::caught(&error), "screen_prompt_read");
                    None
                }
            }
        })
    }

    /// `expectsTurnAfterSubmit(sessionId)`: a message sent now starts a turn that a hook tells of.
    #[must_use]
    pub fn expects_turn_after_submit(&self, session_id: &str) -> bool {
        self.activity_source_of(session_id) == Some(ActivitySource::Hooks)
            && self.telemetry.session_activity(session_id) == Some(ActivityState::Idle)
    }

    /// `pasteQueuesMidTurn(sessionId)`
    #[must_use]
    pub fn paste_queues_mid_turn(&self, session_id: &str) -> bool {
        let session = self.registry.get(session_id);
        session.is_some_and(|session| {
            session
                .agent
                .as_ref()
                .is_some_and(|agent| agent.paste_queues_mid_turn())
        })
    }

    /// `pasteShownAs(sessionId, characters)`
    #[must_use]
    pub fn paste_shown_as(&self, session_id: &str, units: usize) -> Option<Regex> {
        let long_paste = self
            .registry
            .get(session_id)?
            .agent
            .as_ref()?
            .long_paste_shown_as()?;
        (units > long_paste.over_characters).then_some(long_paste.pattern)
    }

    /// `getPromptEndKeys(sessionId)`
    #[must_use]
    pub fn prompt_end_keys(&self, session_id: &str) -> String {
        let session = self.registry.get(session_id);
        let agent = session.and_then(|session| session.agent.clone());
        agent.map_or_else(String::new, |agent| agent.prompt_end_keys())
    }

    /// `bracketedPasteMode(sessionId)`. `None` while the host has not told.
    #[must_use]
    pub fn bracketed_paste_mode(&self, session_id: &str) -> Option<bool> {
        self.bracketed_paste.borrow().get(session_id).copied()
    }
}

impl SafePointReader for SessionManager {
    fn automated_keys_blocker(&self, session_id: &str) -> Option<String> {
        self.automated_keys_blocker(session_id)
    }

    fn open_work(&self, session_id: &str) -> OpenWork {
        self.telemetry.open_work(session_id)
    }

    fn activity_stats_snapshot(&self, session_id: &str) -> Option<ActivityStatsSnapshot> {
        self.telemetry.activity_stats_snapshot(session_id)
    }

    fn pending_draft(&self, session_id: &str) -> Option<String> {
        self.pending_draft(session_id)
    }

    fn activity(&self, session_id: &str) -> Option<ActivityState> {
        self.shown_activity(session_id)
    }
}

impl TypingSessions for SessionManager {
    fn events(&self) -> &Events {
        &self.events
    }

    fn subscribe_data_tap(&self, session_id: &str) -> Box<dyn Any> {
        Box::new(self.tap_output(session_id))
    }

    fn automated_keys_blocker(&self, session_id: &str) -> Option<String> {
        self.automated_keys_blocker(session_id)
    }

    fn automated_keys_screen_blocker(
        &self,
        session_id: &str,
    ) -> LocalBoxFuture<'static, Option<String>> {
        self.automated_keys_screen_blocker(session_id)
    }

    fn write(&self, session_id: &str, data: &str) {
        self.write(session_id, data, WriteOrigin::System);
    }

    fn write_raw(&self, session_id: &str, data: &str) {
        self.write_raw(session_id, data);
    }

    fn note_sent_text(&self, session_id: &str, text: &str) {
        self.note_sent_text(session_id, text);
    }

    fn drain(&self, session_id: &str) -> LocalBoxFuture<'static, ()> {
        self.drain(session_id)
    }

    fn expects_turn_after_submit(&self, session_id: &str) -> bool {
        self.expects_turn_after_submit(session_id)
    }

    fn paste_shown_as(&self, session_id: &str, units: usize) -> Option<Regex> {
        self.paste_shown_as(session_id, units)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_conversation_claimed_longest_ago_is_forgotten_and_a_new_claim_counts_from_now() {
        let mut claimed = IndexMap::new();
        for number in 0..CLAIMED_AGENT_SESSION_ID_LIMIT {
            claim(&mut claimed, &format!("agent-{number}"), "session-1");
        }
        claim(&mut claimed, "agent-0", "session-2");
        claim(&mut claimed, "agent-new", "session-3");

        assert_eq!(claimed.len(), 512);
        assert_eq!(
            claimed.get("agent-0").map(String::as_str),
            Some("session-2")
        );
        assert_eq!(claimed.get("agent-1"), None);
        assert!(claimed.contains_key("agent-2") && claimed.contains_key("agent-new"));
    }
}
