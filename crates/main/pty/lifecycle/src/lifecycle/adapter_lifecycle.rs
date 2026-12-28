//! What an adapter keeps for a session: attached at its start, let go at its end.

use std::rc::Rc;
use std::sync::Arc;

use kangentic_agent_launch::plan_approval::PlanApprovalSpawns;
use kangentic_analytics::analytics::handled_report::ChokepointReporter;
use kangentic_shared_types::SessionUsagePatch;

use crate::agent_parser::AgentParser;
use crate::readers::{at_stage, logged, short};
use crate::session_row::SessionRow;

/// `SessionContext`: what an adapter can do for the session it is attached to.
pub struct SessionContext {
    pub session_id: String,
    /// Adds to the session's usage, for as long as the session has a row.
    pub apply_usage: Rc<dyn Fn(SessionUsagePatch)>,
    /// The terminal ran already, on a host this computer connected to again.
    pub taking_back: bool,
}

/// `attachAdapter(session, context)`
pub fn attach_adapter(row: &dyn SessionRow, context: SessionContext) {
    let attachment = row
        .agent_parser()
        .and_then(|agent| agent.attach_session(context));
    if let Some(attachment) = attachment {
        row.set_adapter_attachment(attachment);
    }
}

/// `disposeAdapterAttachment(session)`
pub fn dispose_adapter_attachment(row: &dyn SessionRow) {
    if let Some(dispose) = row.take_adapter_attachment() {
        dispose();
    }
}

/// Lets go of what a command holds: the hooks its adapter wrote into the folder, and the plan decision its
/// hook would ask for.
pub struct CommandHolds {
    pub plan_approvals: Arc<PlanApprovalSpawns>,
    /// The session manager's.
    pub reporter: Arc<ChokepointReporter>,
    /// `void settleHostFiles(sessionId)`: starts to send the files a host still has to get.
    pub settle_host_files: Box<dyn Fn(&str)>,
}

impl CommandHolds {
    /// `releaseCommandHold(agentParser, commandCwd, sessionId)`. Most callers handle another failure, so a
    /// failure here is reported and goes no further.
    pub fn release(&self, agent: Option<&dyn AgentParser>, command_cwd: &str, session_id: &str) {
        self.plan_approvals.forget(session_id);
        if let Some(Err(error)) = agent.map(|agent| agent.remove_hooks(command_cwd, session_id)) {
            self.reporter.report(&error, at_stage("hooks_release"));
            let (session, error) = (short(session_id), logged(&error));
            tracing::error!("[ADAPTER] Releasing the hold of session {session} failed: {error}");
        }
        (self.settle_host_files)(session_id);
    }

    /// `removeAdapterHooks(session)`
    pub fn remove_adapter_hooks(&self, row: &dyn SessionRow) {
        self.release(row.agent_parser().as_deref(), &row.command_cwd(), &row.id());
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use kangentic_agent_launch::plan_approval::SpawnedSession;
    use kangentic_analytics::analytics::caught::Caught;
    use serde_json::json;

    use super::*;
    use crate::testing::log::StoryLog;
    use crate::testing::reports::session_manager_reporter;
    use crate::testing::rows::FakeRow;

    struct Hooks {
        log: StoryLog,
        failure: Option<Caught>,
    }

    impl AgentParser for Hooks {
        fn remove_hooks(&self, directory: &str, session_id: &str) -> Result<(), Caught> {
            self.log.push(format!("remove {directory} {session_id}"));
            self.failure.clone().map_or(Ok(()), Err)
        }
    }

    const ID: &str = "abcd1234-5678-90ef";

    fn holds(log: &StoryLog) -> CommandHolds {
        let settled = log.clone();
        let holds = CommandHolds {
            plan_approvals: Arc::default(),
            reporter: session_manager_reporter(log),
            settle_host_files: Box::new(move |id| settled.push(format!("settle {id}"))),
        };
        holds.plan_approvals.note(
            ID,
            SpawnedSession {
                session_dir: "/s".to_owned(),
                bypass_available: false,
            },
        );
        holds
    }

    /// The cases of `adapter-lifecycle.test.ts`, and that the plan decision is let go of first.
    #[test]
    fn lets_go_of_a_commands_hold() {
        for (failure, more) in [
            (None, vec![]),
            (
                Some(Caught::named("Error", "EBUSY: settings file locked")),
                vec![
                    json!("report hooks_release Error"),
                    json!(
                        "[ADAPTER] Releasing the hold of session abcd1234 failed: Error: EBUSY: settings file locked"
                    ),
                ],
            ),
        ] {
            let log = StoryLog::default();
            let holds = holds(&log);
            let agent = Rc::new(Hooks {
                log: log.clone(),
                failure,
            });
            let row = FakeRow::with_agent(ID, "/project/.kangentic/worktrees/1", Some(agent));
            log.with_warnings(|| holds.remove_adapter_hooks(&*row));
            let mut expected = vec![json!(format!(
                "remove /project/.kangentic/worktrees/1 {ID}"
            ))];
            expected.extend(more);
            expected.push(json!(format!("settle {ID}")));
            assert_eq!(log.take(), expected);
            assert!(holds.plan_approvals.get(ID).is_none());
        }
    }

    #[test]
    fn a_session_with_no_agent_has_only_its_files_to_settle() {
        let log = StoryLog::default();
        holds(&log).release(None, "/project", ID);
        assert_eq!(log.take(), [json!(format!("settle {ID}"))]);
    }

    struct Attaches(Rc<RefCell<Vec<String>>>, bool);

    impl AgentParser for Attaches {
        fn attach_session(&self, context: SessionContext) -> Option<Box<dyn FnOnce()>> {
            let log = self.0.clone();
            log.borrow_mut()
                .push(format!("attach {}", context.session_id));
            self.1.then(|| {
                Box::new(move || log.borrow_mut().push("dispose".to_owned())) as Box<dyn FnOnce()>
            })
        }
    }

    #[test]
    fn ends_an_attachment_once() {
        for keeps in [true, false] {
            let log = Rc::<RefCell<Vec<String>>>::default();
            let row =
                FakeRow::with_agent(ID, "/project", Some(Rc::new(Attaches(log.clone(), keeps))));
            let context = SessionContext {
                session_id: ID.to_owned(),
                apply_usage: Rc::new(|_| {}),
                taking_back: false,
            };
            attach_adapter(&*row, context);
            dispose_adapter_attachment(&*row);
            dispose_adapter_attachment(&*row);
            assert_eq!(log.borrow().len(), if keeps { 2 } else { 1 });
        }
    }
}
