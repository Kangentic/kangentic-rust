//! What becomes of a Command Terminal that ended: its leftovers, and the conversation it held.

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::agent::cli_target::{CliPlace, place_of_record};
use kangentic_automations::stop_script::TerminalStopTask;
use kangentic_db_repositories::CommandTerminalHistoryRow;
use kangentic_ipc_helpers::command_terminal_background_session::{
    EndedCommandTerminal, EndedCommandTerminals,
};
use kangentic_ipc_helpers::command_terminal_browser::TerminalStarts;
use kangentic_ipc_helpers::command_terminal_history::TerminalHistoryApp;
use kangentic_ipc_helpers::command_terminal_leftovers::{
    CommandTerminalLeftovers, LaterReapOutcome, LeftoverApp, ReapAttempt, ReapReportHold,
    RespawnOutcome,
};
use kangentic_ipc_helpers::task_cleanup::outside::ReapCaller;
use kangentic_ipc_helpers::task_cleanup::{ReapOptions, TaskCleanup};
use kangentic_pty_sessions::reports::task_reap;
use kangentic_shared_domain::sessions::is_command_terminal_session;
use kangentic_shared_types::{CommandTerminalHistorySearchResult, Session, SessionStatus, ipc};
use kangentic_workflows::app::Projects;
use serde_json::json;

use super::super::listeners::RemoteRows;
use crate::app::{AppState, Failure, HANDLER_STEP, Reports, Sessions, Windows};
use crate::command_terminals::{LostTerminalReaps, TerminalAgents};

/// `reapTaskLeftovers`
pub trait TaskReaps {
    fn reap(
        &self,
        project_path: String,
        task: TerminalStopTask,
        options: ReapOptions,
    ) -> LocalBoxFuture<'static, ()>;
}

impl TaskReaps for Rc<TaskCleanup> {
    fn reap(
        &self,
        project_path: String,
        task: TerminalStopTask,
        options: ReapOptions,
    ) -> LocalBoxFuture<'static, ()> {
        let cleanup = Self::clone(self);
        Box::pin(async move {
            // No worktree goes after a Command Terminal's reap, so nobody asks what it found.
            cleanup
                .reap_task_leftovers(Some(&project_path), &[task], options)
                .await;
        })
    }
}

/// Reaps what the agent of a Command Terminal left running.
#[derive(Clone)]
pub struct TerminalReaps {
    pub reaps: Rc<dyn TaskReaps>,
    /// Who asks: `CommandTerminal` after an ordinary end, `LostCommandTerminal` after the terminal host was lost.
    pub caller: ReapCaller,
    /// `new TaskReapReportHold()`
    pub holds: Rc<dyn Fn() -> Rc<dyn ReapReportHold>>,
}

impl LostTerminalReaps for TerminalReaps {
    fn hold_reports(&self) -> Rc<dyn ReapReportHold> {
        (self.holds)()
    }

    fn reap(
        &self,
        leftovers: &CommandTerminalLeftovers,
        hold: Rc<dyn ReapReportHold>,
    ) -> LocalBoxFuture<'static, Result<bool, Failure>> {
        let is_incomplete = Rc::new(Cell::new(false));
        let incomplete = Rc::clone(&is_incomplete);
        let task = TerminalStopTask {
            id: leftovers.id.clone(),
            worktree_path: None,
            title: Some(leftovers.title.clone()),
        };
        let options = ReapOptions {
            wsl_distros: leftovers.wsl_distros.clone(),
            skip_stop_script: true,
            on_incomplete: Some(Rc::new(move || incomplete.set(true))),
            report_hold: Some(hold),
            ..ReapOptions::of(self.caller)
        };
        let reaping = self
            .reaps
            .reap(leftovers.project_path.clone(), task, options);
        Box::pin(async move {
            reaping.await;
            // Nothing else ever reaps under this tag, so whoever asked has to try again.
            Ok(!is_incomplete.get())
        })
    }
}

impl fmt::Debug for TerminalReaps {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TerminalReaps")
            .field("caller", &self.caller)
            .finish_non_exhaustive()
    }
}

/// `sessionManager`, for the tags of its terminals.
pub trait TerminalTags: Sessions {
    /// `hasLiveOrStartingSession`
    fn has_live_or_starting(&self, task_id: &str) -> bool;
}

/// `CommandTerminalLeftoverDeps`
#[derive(Clone)]
pub struct LeftoverAnswers {
    pub app: Rc<dyn AppState>,
    pub reaps: Rc<dyn LostTerminalReaps>,
    pub sessions: Rc<dyn TerminalTags>,
    pub starts: Rc<dyn TerminalStarts>,
    pub ended: Rc<EndedCommandTerminals>,
}

impl LeftoverAnswers {
    /// Whether a start holds the slot of that session. It does so before its own session is there.
    fn is_slot_starting(&self, session: &Session) -> bool {
        let slot = session
            .command_terminal_slot
            .as_ref()
            .and_then(Option::as_deref);
        slot.is_some_and(|slot| {
            !slot.is_empty() && self.starts.is_slot_starting(&session.project_id, slot)
        })
    }
}

impl AppState for LeftoverAnswers {
    fn is_shutting_down(&self) -> bool {
        self.app.is_shutting_down()
    }
}

impl LeftoverApp for LeftoverAnswers {
    fn hold_reports(&self) -> Rc<dyn ReapReportHold> {
        self.reaps.hold_reports()
    }

    fn hold_outcome_after_reap(
        &self,
        attempt: ReapAttempt,
        finished: bool,
    ) -> Option<LaterReapOutcome> {
        let outcome = task_reap::hold_outcome_after_reap(attempt == ReapAttempt::Later, finished)?;
        Some(match outcome {
            task_reap::LaterReapOutcome::Failed => LaterReapOutcome::Failed,
            task_reap::LaterReapOutcome::Done => LaterReapOutcome::Done,
            task_reap::LaterReapOutcome::Skipped => LaterReapOutcome::Skipped,
            task_reap::LaterReapOutcome::NoneDue => LaterReapOutcome::NoneDue,
        })
    }

    fn reap(
        &self,
        leftovers: &CommandTerminalLeftovers,
        hold: Rc<dyn ReapReportHold>,
    ) -> LocalBoxFuture<'static, Result<bool, Failure>> {
        self.reaps.reap(leftovers, hold)
    }

    fn tag_is_live(&self, session: &Session) -> bool {
        self.sessions.has_live_or_starting(&session.task_id) || self.is_slot_starting(session)
    }

    fn stop_background_session(
        &self,
        ended: EndedCommandTerminal,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let terminals = Rc::clone(&self.ended);
        Box::pin(async move {
            terminals.stop_background_session(&ended).await;
            Ok(())
        })
    }

    fn will_restore(&self, session: &Session) -> bool {
        self.starts.will_restore(session)
    }

    fn respawn_outcome(&self, session: &Session) -> RespawnOutcome {
        if self.is_slot_starting(session) {
            return RespawnOutcome::Starting;
        }
        let is_back = self.sessions.list().iter().any(|live| {
            is_command_terminal_session(live)
                && live.project_id == session.project_id
                && live.task_id == session.task_id
                && live.status != SessionStatus::Exited
        });
        if is_back {
            RespawnOutcome::Back
        } else {
            RespawnOutcome::Gone
        }
    }
}

impl fmt::Debug for LeftoverAnswers {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LeftoverAnswers")
            .finish_non_exhaustive()
    }
}

/// The places where the files of a conversation can be.
pub trait HistoryPlaces {
    /// `mayReadPlaceUnattended`: whether a look there starts nothing. A stopped WSL distro would start.
    fn may_read(&self, place: Option<CliPlace>) -> LocalBoxFuture<'static, bool>;
}

/// `retrievalService`, for the text of Command Terminals.
pub trait TerminalIndex {
    /// `scheduleCommandTerminalIndex`
    fn schedule(&self, project_id: &str, agent_session_id: &str);

    /// `searchCommandTerminalText`
    fn search(
        &self,
        project_id: &str,
        query: &str,
    ) -> LocalBoxFuture<'static, Result<CommandTerminalHistorySearchResult, Failure>>;
}

/// `CommandTerminalHistoryDeps`
#[derive(Clone)]
pub struct HistoryAnswers {
    pub agents: Rc<dyn TerminalAgents>,
    pub places: Rc<dyn HistoryPlaces>,
    pub index: Rc<dyn TerminalIndex>,
    pub windows: Rc<dyn Windows>,
    pub projects: Rc<dyn Projects>,
    pub remote: Rc<dyn RemoteRows>,
    /// `claimCommandTerminalRestore`
    pub claim_restore: Rc<dyn Fn(&str)>,
    pub reports: Rc<dyn Reports>,
}

impl TerminalHistoryApp for HistoryAnswers {
    fn conversation_available(
        &self,
        row: &CommandTerminalHistoryRow,
    ) -> LocalBoxFuture<'static, Result<bool, Failure>> {
        let agent = self.agents.get(&row.agent_name);
        let Some(agent) = agent.filter(|agent| agent.resumes_by_id()) else {
            return Box::pin(async { Ok(false) });
        };
        let place = place_of_record(row.cli_target.as_deref());
        // Only the host can say that a conversation is gone. What is here of it is a copy that is empty until it
        // arrives.
        if matches!(place, Some(CliPlace::Ssh(_))) {
            return Box::pin(async { Ok(true) });
        }
        let may_read = self.places.may_read(place.clone());
        let (conversation, cwd) = (row.agent_session_id.clone(), row.cwd.clone());
        let reports = Rc::clone(&self.reports);
        Box::pin(async move {
            // A row whose place cannot be read stays. A resume finds out.
            if !may_read.await {
                return Ok(true);
            }
            let located =
                agent.locate_session_history_file(&conversation, &cwd, place.as_ref(), None);
            match located.await {
                Ok(file) => Ok(file.is_some()),
                // A look that failed does not show it gone, and the history deletes the row of one that is.
                Err(error) => {
                    let tags = [("area", "command_terminal"), ("step", "history_locate")];
                    reports.report(HANDLER_STEP, &error, &tags, &[]);
                    Ok(true)
                }
            }
        })
    }

    fn notify_changed(&self, project_id: &str) {
        let channel = ipc::COMMAND_TERMINAL_HISTORY_CHANGED;
        self.windows.broadcast(channel, &[json!(project_id)]);
    }

    fn conversation_ended(&self, project_id: &str, agent_session_id: &str) {
        self.index.schedule(project_id, agent_session_id);
    }

    fn search_text(
        &self,
        project_id: &str,
        query: &str,
    ) -> LocalBoxFuture<'static, Result<CommandTerminalHistorySearchResult, Failure>> {
        self.index.search(project_id, query)
    }

    fn claim_restore(&self, project_id: &str) {
        (self.claim_restore)(project_id);
    }

    fn remote_conversation_ids(&self, project_id: &str) -> Vec<String> {
        let read = || -> Result<Vec<String>, Failure> {
            let project = self.projects.get(project_id)?;
            if project.is_none_or(|project| project.remote.is_none()) {
                return Ok(Vec::new());
            }
            let held = self.remote.conversations(project_id)?.into_iter().flatten();
            Ok(held
                .filter(|conversation| !conversation.is_empty())
                .collect())
        };
        // The original throws here, into whoever asked for the list. The history of the port asks for one that is
        // always there.
        read().unwrap_or_else(|error| {
            tracing::warn!("[command-terminal] could not read the terminals of the host: {error}");
            Vec::new()
        })
    }
}

impl fmt::Debug for HistoryAnswers {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("HistoryAnswers")
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use futures_util::FutureExt as _;

    use super::*;

    type Asked = (String, TerminalStopTask, ReapOptions);

    /// Writes down what was asked, and can say that it did not get to the end.
    #[derive(Default)]
    struct Reaps {
        asked: RefCell<Vec<Asked>>,
        gets_stuck: Cell<bool>,
    }

    impl TaskReaps for Reaps {
        fn reap(
            &self,
            project_path: String,
            task: TerminalStopTask,
            options: ReapOptions,
        ) -> LocalBoxFuture<'static, ()> {
            if self.gets_stuck.get()
                && let Some(on_incomplete) = &options.on_incomplete
            {
                on_incomplete();
            }
            self.asked.borrow_mut().push((project_path, task, options));
            Box::pin(async {})
        }
    }

    struct Hold;

    impl ReapReportHold for Hold {
        fn settle(&self, _: LaterReapOutcome) {}
    }

    #[test]
    fn what_a_command_terminal_left_is_reaped_under_its_own_tag_and_no_stop_script_runs() {
        let reaps = Rc::new(Reaps::default());
        let terminals = TerminalReaps {
            reaps: reaps.clone(),
            caller: ReapCaller::LostCommandTerminal,
            holds: Rc::new(|| Rc::new(Hold)),
        };
        let leftovers = CommandTerminalLeftovers {
            project_path: "/repos/made-up".to_owned(),
            id: "tag".to_owned(),
            title: "Terminal 2".to_owned(),
            wsl_distros: vec!["Ubuntu".to_owned()],
        };
        let reap = || {
            let reaping = terminals.reap(&leftovers, terminals.hold_reports());
            reaping.now_or_never().unwrap().unwrap()
        };

        assert!(reap());
        // One that did not get to the end is told, so that somebody tries again.
        reaps.gets_stuck.set(true);
        assert!(!reap());

        let asked = reaps.asked.borrow();
        let (project_path, task, options) = &asked[0];
        assert_eq!(project_path, "/repos/made-up");
        assert_eq!(task.id, "tag");
        assert_eq!(task.title.as_deref(), Some("Terminal 2"));
        assert_eq!(task.worktree_path, None);
        assert_eq!(options.wsl_distros, ["Ubuntu"]);
        assert!(options.skip_stop_script);
        assert!(matches!(options.caller, ReapCaller::LostCommandTerminal));
        assert!(options.report_hold.is_some());
    }
}
