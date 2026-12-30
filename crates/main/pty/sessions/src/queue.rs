//! The line of starts that wait for a free agent slot.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ChokepointDetails, ChokepointReporter};
use kangentic_pty_lifecycle::main_thread::MainThread;
use kangentic_shared_domain::sessions::{SessionOwner, is_shell_pane_session, takes_no_agent_slot};
use kangentic_shared_types::{ShellPaneOwner, SpawnSessionInput};

use crate::reports::logged;
use crate::turns::{next_turn, start_now};

/// What a gate reads about a start.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct GatedInput<'a> {
    pub task_id: &'a str,
    pub project_id: &'a str,
    pub transient: bool,
    pub workflow_id: Option<&'a str>,
    pub shell_for: Option<&'a ShellPaneOwner>,
    pub design_agent_for: Option<&'a str>,
}

impl<'a> From<&'a SpawnSessionInput> for GatedInput<'a> {
    fn from(input: &'a SpawnSessionInput) -> Self {
        Self {
            task_id: &input.task_id,
            project_id: &input.project_id,
            transient: input.transient.unwrap_or_default(),
            workflow_id: input.workflow_id.as_ref().and_then(Option::as_deref),
            shell_for: input.shell_for.as_ref().and_then(Option::as_ref),
            design_agent_for: input.design_agent_for.as_ref().and_then(Option::as_deref),
        }
    }
}

impl SessionOwner for GatedInput<'_> {
    fn is_transient(&self) -> bool {
        self.transient
    }

    fn workflow_id(&self) -> Option<&str> {
        self.workflow_id
    }

    fn shell_for(&self) -> Option<&ShellPaneOwner> {
        self.shell_for
    }

    fn design_agent_for(&self) -> Option<&str> {
        self.design_agent_for
    }
}

/// A Command Terminal, a workflow's own agent and a shell pane belong to no column.
#[must_use]
pub fn is_column_exempt(input: &GatedInput<'_>) -> bool {
    input.transient
        || input.workflow_id.is_some_and(|id| !id.is_empty())
        || is_shell_pane_session(input)
}

/// A limit the queue cannot see for itself, which is a column's agent limit. A gate that fails lets every
/// start through, because a limit that cannot be read must not strand a task.
pub trait QueueGate {
    /// Whether this start has to wait although a slot is free.
    ///
    /// # Errors
    /// When the limit cannot be read.
    fn must_wait(&self, input: &GatedInput<'_>, queued: &[GatedInput<'_>]) -> Result<bool, Caught>;

    /// The place in the line of the next start, or `None` when none can go.
    ///
    /// # Errors
    /// When the limit cannot be read. The head of the line then starts.
    fn pick(&self, queued: &[GatedInput<'_>]) -> Result<Option<usize>, Caught>;

    /// How many wait for the gate and not for a slot.
    ///
    /// # Errors
    /// When the limit cannot be read. None are then counted.
    fn count_blocked(&self, queued: &[GatedInput<'_>]) -> Result<usize, Caught>;
}

/// Who starts what the queue lets go.
pub trait QueueHost {
    /// How many agent slots are taken.
    fn active_count(&self) -> usize;
    fn is_shutting_down(&self) -> bool;
    /// Ends once the session counts as active, or has failed. It begins within the call.
    fn spawn(&self, input: SpawnSessionInput) -> LocalBoxFuture<'static, Result<(), Caught>>;
}

/// `SessionQueue`
pub struct SessionQueue {
    host: Weak<dyn QueueHost>,
    main: MainThread,
    reporter: Arc<ChokepointReporter>,
    /// Each has its id.
    waiting: RefCell<Vec<SpawnSessionInput>>,
    /// Infinity while the queue is off.
    max_concurrent: Cell<f64>,
    gate: RefCell<Option<Rc<dyn QueueGate>>>,
    is_processing: Cell<bool>,
    /// A slot came free while the line was already being worked on.
    is_dirty: Cell<bool>,
}

impl SessionQueue {
    pub fn new(
        host: Weak<dyn QueueHost>,
        main: MainThread,
        reporter: Arc<ChokepointReporter>,
        max_concurrent: f64,
    ) -> Self {
        Self {
            host,
            main,
            reporter,
            waiting: RefCell::default(),
            max_concurrent: Cell::new(max_concurrent),
            gate: RefCell::default(),
            is_processing: Cell::default(),
            is_dirty: Cell::default(),
        }
    }

    pub fn set_max_concurrent(self: &Rc<Self>, max: f64) {
        self.max_concurrent.set(max);
        self.notify_slot_freed();
    }

    pub fn max_concurrent_sessions(&self) -> f64 {
        self.max_concurrent.get()
    }

    /// Starts nothing. A gate that lets go of a start needs [`notify_slot_freed`](Self::notify_slot_freed)
    /// after it.
    pub fn set_gate(&self, gate: Rc<dyn QueueGate>) {
        *self.gate.borrow_mut() = Some(gate);
    }

    /// Whether every slot is taken.
    fn is_full(&self) -> bool {
        let active = self.host.upgrade().map_or(0, |host| host.active_count());
        #[expect(clippy::cast_precision_loss, reason = "nobody runs 2^53 agents")]
        let active = active as f64;
        active >= self.max_concurrent.get()
    }

    /// Whether a new start has to wait: every slot is taken, or the gate holds it.
    pub fn should_queue(&self, input: Option<&GatedInput<'_>>) -> bool {
        if input.is_some_and(takes_no_agent_slot) {
            return false;
        }
        self.is_full() || input.is_some_and(|input| self.gate_blocks(input))
    }

    /// Whether the gate holds this start, however many slots are free.
    pub fn gate_blocks(&self, input: &GatedInput<'_>) -> bool {
        self.ask_gate("mustWait threw, admitting", false, |gate, queued| {
            gate.must_wait(input, queued)
        })
    }

    /// What the gate answers, or `otherwise` with no gate or one that failed.
    fn ask_gate<T>(
        &self,
        failed: &str,
        otherwise: T,
        ask: impl FnOnce(&dyn QueueGate, &[GatedInput<'_>]) -> Result<T, Caught>,
    ) -> T {
        let Some(gate) = self.gate.borrow().clone() else {
            return otherwise;
        };
        let waiting = self.waiting.borrow().clone();
        let queued: Vec<GatedInput<'_>> = waiting.iter().map(GatedInput::from).collect();
        ask(&*gate, &queued).unwrap_or_else(|error| {
            self.report(&error, "queue_gate");
            tracing::error!("[SessionQueue] {failed}: {}", logged(&error));
            otherwise
        })
    }

    fn report(&self, error: &Caught, stage: &str) {
        let details = ChokepointDetails {
            tags: [("stage".to_owned(), stage.to_owned())].into(),
            ..ChokepointDetails::default()
        };
        self.reporter.report(error, details);
    }

    /// Adds a start, which has its id, to the end of the line.
    pub fn enqueue(&self, input: SpawnSessionInput) {
        self.waiting.borrow_mut().push(input);
    }

    fn place_of(&self, session_id: &str) -> Option<usize> {
        let waiting = self.waiting.borrow();
        waiting
            .iter()
            .position(|input| input.id.as_deref() == Some(session_id))
    }

    /// Whether it was waiting.
    pub fn remove(&self, session_id: &str) -> bool {
        let place = self.place_of(session_id);
        if let Some(place) = place {
            self.waiting.borrow_mut().remove(place);
        }
        place.is_some()
    }

    /// Gives a start another command, in the same place. Whether it was waiting.
    pub fn replace_command(&self, session_id: &str, command: &str) -> bool {
        let place = self.place_of(session_id);
        if let Some(place) = place {
            command.clone_into(&mut self.waiting.borrow_mut()[place].command);
        }
        place.is_some()
    }

    /// A slot may have come free. The first start that can go begins within the call.
    pub fn notify_slot_freed(self: &Rc<Self>) {
        start_now(&self.main, self.clone().process());
    }

    /// Lets starts go one at a time, so that each counts as active before the next is judged.
    async fn process(self: Rc<Self>) {
        if self.is_processing.replace(true) {
            self.is_dirty.set(true);
            return;
        }
        loop {
            self.is_dirty.set(false);
            while let Some((host, next)) = self.take_next() {
                let task = next.task_id.clone();
                let started = host.spawn(next).await;
                next_turn().await;
                if let Err(error) = started {
                    self.report(&error, "queued_spawn");
                    tracing::error!(
                        "[SessionQueue] Failed to spawn queued session for task {task}: {}",
                        logged(&error)
                    );
                }
            }
            if !self.is_dirty.get() {
                break;
            }
        }
        self.is_processing.set(false);
    }

    /// Takes the next start out of the line, when one can go.
    fn take_next(&self) -> Option<(Rc<dyn QueueHost>, SpawnSessionInput)> {
        let host = self.host.upgrade()?;
        if self.is_empty() || host.is_shutting_down() || self.is_full() {
            return None;
        }
        let place = self.ask_gate("pick threw, taking the head", Some(0), |gate, queued| {
            gate.pick(queued)
        })?;
        let mut waiting = self.waiting.borrow_mut();
        (place < waiting.len()).then(|| (host, waiting.remove(place)))
    }

    pub fn clear(&self) {
        self.waiting.borrow_mut().clear();
    }

    pub fn len(&self) -> usize {
        self.waiting.borrow().len()
    }

    pub fn is_empty(&self) -> bool {
        self.waiting.borrow().is_empty()
    }

    /// How many wait for the gate, and so have no claim on a slot.
    pub fn blocked_count(&self) -> usize {
        if self.is_empty() {
            return 0;
        }
        self.ask_gate("countBlocked threw, counting none", 0, |gate, queued| {
            gate.count_blocked(queued)
        })
    }

    /// The line, first to last.
    pub fn entries(&self) -> Vec<SpawnSessionInput> {
        self.waiting.borrow().clone()
    }
}

#[cfg(test)]
mod tests {
    use kangentic_shared_domain::sessions::{
        is_command_terminal_session, is_workflow_agent_session,
    };
    use kangentic_shared_types::SpawnSessionInput;
    use serde_json::{Value, json};

    use super::GatedInput;

    #[test]
    fn a_start_that_waits_is_told_apart_as_a_command_terminal_or_a_workflows_agent() {
        let asked = |more: Value| -> SpawnSessionInput {
            let mut input = json!({
                "taskId": "task-1", "projectId": "project-1", "cwd": "/project",
                "startPath": "board", "command": "claude",
            });
            let fields = input.as_object_mut().unwrap();
            fields.extend(more.as_object().unwrap().clone());
            serde_json::from_value(input).unwrap()
        };
        let cases = [
            (json!({}), false, false),
            (json!({ "transient": true }), true, false),
            (
                json!({ "transient": true, "workflowId": "workflow-1" }),
                false,
                true,
            ),
            (json!({ "workflowId": "" }), false, false),
        ];
        for (more, is_command_terminal, is_workflow_agent) in cases {
            let input = asked(more.clone());
            let gated = GatedInput::from(&input);
            assert_eq!(
                is_command_terminal_session(&gated),
                is_command_terminal,
                "{more}"
            );
            assert_eq!(
                is_workflow_agent_session(&gated),
                is_workflow_agent,
                "{more}"
            );
        }
    }
}
