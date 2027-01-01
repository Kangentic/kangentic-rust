//! `command-terminal-restore.ts`: brings the Command Terminals back that ran when the app or its pty host went away. A
//! conversation of the history without an end is one that ran.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};
use std::time::Duration;

use futures_util::future::{Either, select};
use kangentic_db_repositories::CommandTerminalHistoryRow;
use kangentic_ipc_task_lifecycle::command_terminals::command_terminal_background_session::EndedCommandTerminal;
use kangentic_ipc_task_lifecycle::command_terminals::command_terminal_browser::TerminalStarts;
use kangentic_ipc_task_lifecycle::command_terminals::command_terminal_leftovers::{
    COMMAND_TERMINAL_REAP_RETRY_DELAY, CommandTerminalLeftovers, LaterReapOutcome, ReapAttempt,
    ReapReportHold,
};
use kangentic_pty_host::protocol::RemoteLinkState;
use kangentic_pty_output::process_tag::tag::parse_wsl_shell_spec;
use kangentic_shared_domain::command_terminal::{
    MAX_COMMAND_TERMINALS, command_terminal_display_name, command_terminal_slot_number,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    Project, Session, SessionStatus, SpawnSessionInputRestoredGrid, SpawnTransientSessionInput,
    SpawnTransientSessionResult, SshHostConnectionState,
};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use super::slots::slot_of;
use super::{
    CommandTerminalRestoreStart, CommandTerminalStartError, CommandTerminals,
    StartCommandTerminalInput, code_or,
};
use crate::app::{Failure, HANDLER_STEP};
use crate::register_all::detached::detach;

/// `RESTORE_WAIT_CEILING_MS`: longer than this no window waits for the terminals of the last run.
const RESTORE_WAIT_CEILING: Duration = Duration::from_secs(10);

/// What brings back the terminals of one project. Each launch of the app does it once.
#[derive(Default)]
pub(super) struct RestorePass {
    /// The conversations it holds, until it starts them.
    claimed: RefCell<Vec<CommandTerminalHistoryRow>>,
    /// The project, when it is on a host.
    remote_project: RefCell<Option<Project>>,
    is_started: Cell<bool>,
    done: CancellationToken,
}

pub(super) type Passes = RefCell<HashMap<String, Rc<RestorePass>>>;
/// Each token is cancelled when the project's terminals are back.
pub(super) type LostRestores = RefCell<HashMap<String, CancellationToken>>;

/// `LostCommandTerminal`: a terminal that the pty host took down, and that comes back. What it left running is ended
/// only when it does not.
#[derive(Debug, Clone, PartialEq)]
pub struct LostCommandTerminal {
    pub agent_session_id: String,
    pub session_id: String,
    pub slot: Option<String>,
    /// Whether the conversation is held for it.
    pub is_claimed: bool,
    pub ended: EndedCommandTerminal,
    /// The leftovers of its processes, by its tag.
    pub leftovers: CommandTerminalLeftovers,
}

fn report_tags(step: &'static str) -> [(&'static str, &'static str); 2] {
    [("area", "command_terminal"), ("step", step)]
}

/// Only a link that comes up is worth a wait.
const fn is_link_down(state: SshHostConnectionState) -> bool {
    matches!(
        state,
        SshHostConnectionState::Reconnecting
            | SshHostConnectionState::Unreachable
            | SshHostConnectionState::Stopped
    )
}

/// One wait for the terminals that a host still runs.
struct RemoteWait {
    terminals: Rc<CommandTerminals>,
    project: Project,
    host_id: String,
    over: RefCell<Option<oneshot::Sender<bool>>>,
}

impl RemoteWait {
    fn finish(&self, are_back: bool) {
        if let Some(over) = self.over.take() {
            // The one that waited has given up when nobody takes it.
            let _ = over.send(are_back);
        }
    }

    /// Whether a terminal of the host is still to be taken back. One that only starts is not.
    fn has_pending(&self) -> Result<bool, Failure> {
        let parts = &self.terminals.parts;
        let records = parts.remotes.list(&self.project.id)?;
        Ok(records.iter().any(|record| {
            let runs = || {
                let session = parts.sessions.get(&record.session_id);
                session.is_some_and(|session| session.status == SessionStatus::Running)
            };
            record.host_id == self.host_id
                && !parts.remotes.is_launching(&record.session_id)
                && !runs()
        }))
    }

    fn report(&self, error: &Failure) {
        let tags = report_tags("restore_remote_wait");
        let reports = &self.terminals.parts.reports;
        reports.report(HANDLER_STEP, &**error, &tags, &[]);
    }

    async fn reconcile(&self) {
        if let Err(error) = self.take_back().await {
            self.report(&error);
            self.finish(false);
        }
    }

    async fn take_back(&self) -> Result<(), Failure> {
        let parts = &self.terminals.parts;
        if !self.has_pending()? {
            self.finish(true);
            return Ok(());
        }
        if parts
            .clis
            .link_state(&self.host_id)
            .is_some_and(is_link_down)
        {
            self.finish(false);
            return Ok(());
        }
        parts.remotes.recover(&self.project).await;
        if !self.has_pending()? {
            self.finish(true);
        }
        Ok(())
    }

    fn hear(self: &Rc<Self>, host_id: &str, state: RemoteLinkState) {
        if host_id != self.host_id || self.over.borrow().is_none() {
            return;
        }
        match state {
            RemoteLinkState::Connected => {
                let wait = self.clone();
                detach(&*self.terminals.parts.background, async move {
                    wait.reconcile().await
                });
            }
            RemoteLinkState::Reconnecting | RemoteLinkState::Stopped => {
                // In the original this ends in the listener, as an error nobody caught, and the wait goes on.
                match self.has_pending() {
                    Ok(true) => self.finish(false),
                    Ok(false) => {}
                    Err(error) => self.report(&error),
                }
            }
            RemoteLinkState::Connecting => {}
        }
    }
}

/// `byRestoreOrder`: by the slot a terminal had. One without a slot is last, so that it takes no other's.
fn restore_order(row: &CommandTerminalHistoryRow) -> f64 {
    let slot = command_terminal_slot_number(row.slot.as_deref());
    slot.map_or(f64::INFINITY, |number| number.get())
}

impl CommandTerminals {
    /// `claimCommandTerminalRestore`: holds the conversations that a restart brings back, before anybody lists the
    /// earlier ones, which would end them. It works once for each project, and never fails.
    pub fn claim_restore(&self, project_id: &str) {
        self.claimed_pass(project_id);
    }

    fn claimed_pass(&self, project_id: &str) -> Rc<RestorePass> {
        if let Some(pass) = self.passes.borrow().get(project_id) {
            return pass.clone();
        }
        let pass = Rc::new(RestorePass::default());
        self.passes
            .borrow_mut()
            .insert(project_id.to_owned(), pass.clone());
        if let Err(error) = self.claim_rows(project_id, &pass) {
            let tags = report_tags("restore_claim");
            self.parts.reports.report(HANDLER_STEP, &*error, &tags, &[]);
            tracing::warn!("[COMMAND_TERMINAL] restore claim failed (non-fatal): {error}");
        }
        if pass.claimed.borrow().is_empty() && pass.remote_project.borrow().is_none() {
            pass.is_started.set(true);
            pass.done.cancel();
        }
        pass
    }

    fn claim_rows(&self, project_id: &str, pass: &RestorePass) -> Result<(), Failure> {
        let parts = &self.parts;
        let Some(project) = parts.repos.projects.get(project_id)? else {
            return Ok(());
        };
        let folder = project.path.clone();
        if project.remote.as_ref().is_some_and(Option::is_some) {
            *pass.remote_project.borrow_mut() = Some(project);
        }
        if !parts.slots.restores() || !parts.disk.files.exists(&folder) {
            return Ok(());
        }
        for row in parts.history.list_open(project_id) {
            if pass.claimed.borrow().len() == usize::from(MAX_COMMAND_TERMINALS) {
                break;
            }
            if parts
                .history
                .claim_resume(project_id, &row.agent_session_id)?
            {
                pass.claimed.borrow_mut().push(row);
            }
        }
        Ok(())
    }

    /// `startCommandTerminalRestore`: brings back what is held. It works once, after the project's tasks went on, so
    /// that they have the first places. It never fails.
    pub async fn start_restore(&self, project_id: &str) {
        let pass = self.claimed_pass(project_id);
        if pass.is_started.replace(true) {
            return;
        }
        let rows = pass.claimed.take();
        let on_host = pass.remote_project.borrow().clone();
        if let Some(project) = on_host {
            // It never fails here, so the original's `restore_remote` report has no place.
            self.parts.remotes.recover(&project).await;
        }
        self.restore_conversations(project_id, rows, &|_| {}).await;
        pass.done.cancel();
    }

    /// `skipCommandTerminalRestore`: for a project that this app does not own. The app that does brings them back.
    pub fn skip_restore(&self, project_id: &str) {
        let pass = self.claimed_pass(project_id);
        if pass.is_started.replace(true) {
            return;
        }
        pass.claimed.take();
        pass.remote_project.take();
        pass.done.cancel();
    }

    /// `waitForRemoteTerminals`: whether every terminal that the project's host still runs is back. No when its link is
    /// down.
    async fn wait_for_remote(self: &Rc<Self>, project: Project) -> bool {
        let host_id = project.remote.as_ref().and_then(Option::as_ref);
        let Some(host_id) = host_id
            .map(|remote| remote.host_id.clone())
            .filter(|id| !id.is_empty())
        else {
            return true;
        };
        let (sender, over) = oneshot::channel();
        let wait = Rc::new(RemoteWait {
            terminals: self.clone(),
            project,
            host_id,
            over: RefCell::new(Some(sender)),
        });
        let heard: Weak<RemoteWait> = Rc::downgrade(&wait);
        let listening = self
            .parts
            .sessions
            .on_remote_link(Rc::new(move |host_id, state| {
                if let Some(wait) = heard.upgrade() {
                    wait.hear(host_id, state);
                }
            }));
        // Nobody stops it: what it takes back is of use after the wait too.
        detach(&*self.parts.background, {
            let wait = wait.clone();
            async move { wait.reconcile().await }
        });
        let are_back = over.await.unwrap_or_default();
        drop(listening);
        are_back
    }

    /// `waitForCommandTerminalRestore`: whether the terminals of the last run, and those of a lost pty host, are all
    /// back. No when that takes longer than a window can wait. It never fails.
    pub async fn wait_for_restore(self: &Rc<Self>, project_id: &str) -> bool {
        let pass = self.claimed_pass(project_id);
        let lost = self.lost_restores.borrow().get(project_id).cloned();
        let (sender, ceiling) = oneshot::channel();
        let timer = self.parts.timers.after(RESTORE_WAIT_CEILING, move || {
            let _ = sender.send(());
        });
        let restores_over = async {
            pass.done.cancelled().await;
            if let Some(lost) = lost {
                lost.cancelled().await;
            }
            let on_host = pass.remote_project.borrow().clone();
            match on_host {
                Some(project) => self.wait_for_remote(project).await,
                None => true,
            }
        };
        let are_over = match select(Box::pin(restores_over), ceiling).await {
            Either::Left((are_over, _)) => are_over,
            Either::Right(_) => false,
        };
        self.parts.timers.clear(timer);
        are_over
    }

    /// `forgetCommandTerminalRestore`: the project is gone. One that is added at its id starts anew.
    pub fn forget_restore(&self, project_id: &str) {
        self.passes.borrow_mut().remove(project_id);
        self.settle_lost_restore(project_id);
    }

    fn settle_lost_restore(&self, project_id: &str) {
        let lost = self.lost_restores.borrow_mut().remove(project_id);
        if let Some(done) = lost {
            done.cancel();
        }
    }

    /// `claimLostCommandTerminal`: holds the conversation of a terminal that the pty host took down. It has to run
    /// while the terminal is removed, after the history let go of the conversation.
    #[must_use]
    pub fn claim_lost(&self, session: Option<&Session>) -> Option<LostCommandTerminal> {
        let parts = &self.parts;
        let session = session.filter(|session| parts.slots.will_restore(session))?;
        let agent_session_id = session.agent_session_id.clone()?;
        let distro = parse_wsl_shell_spec(&session.shell).and_then(|spec| spec.distro);
        self.lost_restores
            .borrow_mut()
            .entry(session.project_id.clone())
            .or_default();
        let claimed = parts
            .history
            .claim_resume(&session.project_id, &agent_session_id);
        let is_claimed = claimed
            .inspect_err(|error| {
                let short_id = js::first_units(&agent_session_id, 8);
                tracing::warn!(
                    "[COMMAND_TERMINAL] {short_id} could not be held for its restore: {error}"
                );
            })
            .ok()?;
        let label = session
            .command_terminal_label
            .as_ref()
            .and_then(Option::as_deref);
        let slot = session
            .command_terminal_slot
            .as_ref()
            .and_then(Option::as_deref);
        Some(LostCommandTerminal {
            session_id: session.id.clone(),
            slot: slot_of(session).map(str::to_owned),
            is_claimed,
            ended: EndedCommandTerminal {
                agent_name: parts.sessions.agent_name(&session.id),
                agent_session_id: Some(agent_session_id.clone()),
                cwd: session.cwd.clone(),
                cli_target: parts.sessions.cli_target(&session.id),
                account_id: None,
            },
            leftovers: CommandTerminalLeftovers {
                project_path: session.cwd.clone(),
                id: session.task_id.clone(),
                title: command_terminal_display_name(label, slot, (parts.locale)()),
                wsl_distros: distro.into_iter().collect(),
            },
            agent_session_id,
        })
    }

    /// `restoreLostCommandTerminals`: brings back what [`claim_lost`](Self::claim_lost) held. A terminal that does not
    /// come back has ended, with all that it left running. It never fails.
    pub async fn restore_lost(self: &Rc<Self>, project_id: &str, lost: &[LostCommandTerminal]) {
        let parts = &self.parts;
        let reap = |agent_session_id: &str| {
            let lost = lost
                .iter()
                .rev()
                .find(|lost| lost.agent_session_id == agent_session_id);
            if let Some(lost) = lost.filter(|_| !parts.app.is_shutting_down()) {
                let reaping = self.clone().reap_lost(
                    project_id.to_owned(),
                    lost.clone(),
                    ReapAttempt::First,
                    parts.reaps.hold_reports(),
                );
                detach(&*parts.background, reaping);
            }
        };
        let mut rows = Vec::new();
        for terminal in lost {
            let agent_session_id = &terminal.agent_session_id;
            let held = terminal
                .is_claimed
                .then(|| parts.history.find(project_id, agent_session_id));
            if let Some(row) = held.flatten() {
                rows.push(row);
                continue;
            }
            if terminal.is_claimed {
                parts
                    .history
                    .settle_resume(project_id, agent_session_id, None);
            }
            reap(agent_session_id);
        }
        self.restore_conversations(project_id, rows, &reap).await;
        self.settle_lost_restore(project_id);
        // The page of a slot was kept for its terminal. Nobody comes to a slot that is still empty.
        for terminal in lost {
            if let Some(slot) = &terminal.slot {
                parts
                    .browsers
                    .end_if_slot_empty(project_id, slot, &terminal.session_id);
            }
        }
    }

    /// `reapLostCommandTerminal`: ends what a terminal left running. One that does not finish is tried once more, and
    /// only the second failure is reported.
    async fn reap_lost(
        self: Rc<Self>,
        project_id: String,
        lost: LostCommandTerminal,
        attempt: ReapAttempt,
        hold: Rc<dyn ReapReportHold>,
    ) {
        let parts = &self.parts;
        if attempt == ReapAttempt::First {
            parts.ended.stop_background_session(&lost.ended).await;
            // The original waits a turn even with nothing to stop, and whoever comes back goes first.
            tokio::task::yield_now().await;
        }
        let reaped = parts.reaps.reap(&lost.leftovers, hold.clone()).await;
        let is_finished = reaped.unwrap_or_else(|error| {
            tracing::warn!("[COMMAND_TERMINAL] leftover reap failed (non-fatal): {error}");
            false
        });
        // `holdOutcomeAfterReap`
        let outcome = match (attempt, is_finished) {
            (ReapAttempt::First, false) => None,
            (ReapAttempt::First, true) => Some(LaterReapOutcome::NoneDue),
            (ReapAttempt::Later, true) => Some(LaterReapOutcome::Done),
            (ReapAttempt::Later, false) => Some(LaterReapOutcome::Failed),
        };
        if let Some(outcome) = outcome {
            hold.settle(outcome);
            return;
        }
        tracing::info!(
            "[COMMAND_TERMINAL] leftover reap did not finish: reaping once more in {} s",
            COMMAND_TERMINAL_REAP_RETRY_DELAY.as_secs()
        );
        let terminals = self.clone();
        parts
            .timers
            .after(COMMAND_TERMINAL_REAP_RETRY_DELAY, move || {
                let parts = &terminals.parts;
                if parts.app.is_shutting_down() {
                    return;
                }
                let slot = lost.slot.as_deref();
                if parts.sessions.has_live_or_starting(&lost.leftovers.id)
                    || slot.is_some_and(|slot| parts.slots.is_slot_starting(&project_id, slot))
                {
                    hold.settle(LaterReapOutcome::Skipped);
                    return;
                }
                let again = terminals
                    .clone()
                    .reap_lost(project_id, lost, ReapAttempt::Later, hold);
                detach(&*parts.background, again);
            });
    }

    /// `restoreConversations`: one after the other, so that each sees the slots that are taken.
    async fn restore_conversations(
        &self,
        project_id: &str,
        mut rows: Vec<CommandTerminalHistoryRow>,
        on_refused: &dyn Fn(&str),
    ) {
        rows.sort_by(|first, second| restore_order(first).total_cmp(&restore_order(second)));
        let mut used_tags = HashSet::new();
        for row in rows {
            let agent_session_id = &row.agent_session_id;
            if self.parts.app.is_shutting_down() {
                self.parts
                    .history
                    .settle_resume(project_id, agent_session_id, None);
                continue;
            }
            // Two terminals never have one tag.
            let tag = row.task_tag.clone().filter(|tag| !tag.is_empty());
            let tag = tag.filter(|tag| used_tags.insert(tag.clone()));
            if !self.restore_conversation(project_id, &row, tag).await {
                on_refused(agent_session_id);
            }
        }
    }

    /// `restoreConversation`: whether the terminal came back.
    async fn restore_conversation(
        &self,
        project_id: &str,
        row: &CommandTerminalHistoryRow,
        process_tag: Option<String>,
    ) -> bool {
        let short_id = js::first_units(&row.agent_session_id, 8);
        match self.start_restored(project_id, row, process_tag).await {
            Ok(started) => {
                tracing::info!("[COMMAND_TERMINAL] restored {short_id} in {}", started.slot);
                true
            }
            Err(error) => {
                let history = &self.parts.history;
                history.settle_resume(project_id, &row.agent_session_id, None);
                let reason = code_or(&*error, || error.to_string());
                tracing::info!(
                    "[COMMAND_TERMINAL] did not restore {short_id}, it stays in Earlier: {reason}"
                );
                false
            }
        }
    }

    async fn start_restored(
        &self,
        project_id: &str,
        row: &CommandTerminalHistoryRow,
        process_tag: Option<String>,
    ) -> Result<SpawnTransientSessionResult, Failure> {
        let parts = &self.parts;
        // It is long since the conversation was held, and one of a lost host never asked.
        let project = parts.repos.projects.get(project_id)?;
        if !project.is_some_and(|project| parts.disk.files.exists(&project.path)) {
            let text = "The project folder is gone.";
            return Err(CommandTerminalStartError::ConversationGone(text).into());
        }
        let grid = row.last_pty_cols.zip(row.last_pty_rows);
        let start = |slot: Option<String>| {
            let input = StartCommandTerminalInput {
                asked: SpawnTransientSessionInput {
                    project_id: project_id.to_owned(),
                    board_prompt_id: None,
                    slot,
                    branch: None,
                    cols: None,
                    rows: None,
                    resume_agent_session_id: Some(row.agent_session_id.clone()),
                },
                unattended: false,
            };
            let restore = CommandTerminalRestoreStart {
                process_tag: process_tag.clone(),
                grid: grid.map(|(cols, rows)| SpawnSessionInputRestoredGrid { cols, rows }),
                ..CommandTerminalRestoreStart::default()
            };
            self.start(input, Some(restore))
        };
        match start(row.slot.clone()).await {
            Err(error)
                if matches!(
                    error.downcast_ref(),
                    Some(CommandTerminalStartError::SlotTaken(_))
                ) =>
            {
                start(None).await
            }
            started => started,
        }
    }
}
