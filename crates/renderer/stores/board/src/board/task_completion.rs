//! A card that was dropped on Done: it flies, and is saved once the flight is over and the user agreed.

use kangentic_i18n::t;
use kangentic_shared_types::TaskMoveInput;

use super::Board;
use super::completion_gate::CompletionGate;
use super::state::{BoardState, CompletingTask};
use crate::Shared;
use crate::flow::Running;
use crate::window::{InProject, Toast, ToastTask, ToastVariant};

impl BoardState {
    pub fn add_completing_task_id(&mut self, task_id: &str) {
        if !self.completing_task_ids.contains(task_id) {
            self.completing_task_ids.change(|ids| {
                ids.insert(task_id.to_owned());
            });
        }
    }

    pub fn remove_completing_task_id(&mut self, task_id: &str) {
        if self.completing_task_ids.contains(task_id) {
            self.completing_task_ids.change(|ids| {
                ids.shift_remove(task_id);
            });
        }
    }

    pub fn clear_recently_archived(&mut self) {
        self.recently_archived_id = None;
    }

    fn begin_completion(&mut self, completing: &Shared<CompletingTask>, gated: bool) {
        let task_id = &completing.task_id;
        self.completing_task = Some(completing.clone());
        self.tasks
            .change(|tasks| tasks.retain(|task| task.id != *task_id));
        self.completing_task_ids.change(|ids| {
            ids.insert(task_id.clone());
        });
        self.completion_gates.change(|gates| {
            gates.insert(
                task_id.clone(),
                CompletionGate::new(completing.clone(), gated),
            );
        });
    }

    /// Changes a gate that `needs` it.
    fn change_gate(
        &mut self,
        task_id: &str,
        needs: impl FnOnce(&CompletionGate) -> bool,
        change: impl FnOnce(&mut CompletionGate),
    ) {
        if self.completion_gates.get(task_id).is_some_and(needs) {
            self.completion_gates.change(|gates| {
                if let Some(gate) = gates.get_mut(task_id) {
                    change(gate);
                }
            });
        }
    }

    fn drop_gate(&mut self, task_id: &str) {
        if self.completion_gates.contains_key(task_id) {
            self.completion_gates.change(|gates| {
                gates.shift_remove(task_id);
            });
        }
    }

    fn land(&mut self, task_id: &str) {
        if self
            .completing_task
            .as_ref()
            .is_some_and(|flying| flying.task_id == task_id)
        {
            self.completing_task = None;
        }
    }
}

impl Board {
    /// Lets a card fly to Done, or ends the flight that shows. `gated` says that the user has to agree before
    /// it is saved. Only one card flies: the one before it has arrived.
    pub fn set_completing_task(&self, completing: Option<&Shared<CompletingTask>>, gated: bool) {
        let previous = self.get().completing_task.clone();
        if let Some(previous) = previous
            && completing.is_none_or(|completing| completing.task_id != previous.task_id)
        {
            self.mark_completion_animation_done(&previous.task_id);
        }
        self.set(|state| match completing {
            Some(completing) => state.begin_completion(completing, gated),
            None => state.completing_task = None,
        });
    }

    pub fn mark_completion_animation_done(&self, task_id: &str) {
        self.set(|state| {
            state.change_gate(
                task_id,
                |gate| !gate.animation_done,
                |gate| gate.animation_done = true,
            );
        });
        self.save_completion_when_ready(task_id);
    }

    pub fn approve_completion(&self, task_id: &str) {
        self.set(|state| {
            state.change_gate(task_id, |gate| !gate.approved, |gate| gate.approved = true);
        });
        self.save_completion_when_ready(task_id);
    }

    /// Puts the card back on the board.
    pub fn cancel_completion(&self, task_id: &str) {
        self.set(|state| {
            state.land(task_id);
            state.remove_completing_task_id(task_id);
            if let Some(gate) = state.completion_gates.get(task_id) {
                let task = gate.completing.task.clone();
                state.drop_gate(task_id);
                if !state.tasks.iter().any(|task| task.id == task_id) {
                    state.tasks.change(|tasks| tasks.push(task));
                }
            }
        });
        drop(self.load_board());
    }

    /// Saves the card that flies now, whatever it still waits for.
    pub fn finalize_completion(&self) -> Running<()> {
        let board = self.clone();
        self.start(async move {
            let Some(completing) = board.get().completing_task.clone() else {
                return;
            };
            let task_id = &completing.task_id;
            board.set(|state| {
                state.completion_gates.change(|gates| {
                    let gate = gates
                        .entry(task_id.clone())
                        .or_insert_with(|| CompletionGate::new(completing.clone(), false));
                    gate.animation_done = true;
                    gate.approved = true;
                });
            });
            board.save_completion(task_id).await;
        })
    }

    fn save_completion_when_ready(&self, task_id: &str) {
        let is_ready = self
            .get()
            .completion_gates
            .get(task_id)
            .is_some_and(CompletionGate::can_persist);
        if is_ready {
            let (board, task_id) = (self.clone(), task_id.to_owned());
            drop(self.start(async move { board.save_completion(&task_id).await }));
        }
    }

    async fn save_completion(&self, task_id: &str) {
        let completing = match self.get().completion_gates.get(task_id) {
            Some(gate) if !gate.persist_started => gate.completing.clone(),
            _ => return,
        };
        self.set(|state| state.change_gate(task_id, |_| true, |gate| gate.persist_started = true));
        self.set(|state| state.land(task_id));

        let project_id = completing.project_id.clone();
        let input = TaskMoveInput {
            task_id: task_id.to_owned(),
            target_swimlane_id: completing.target_swimlane_id.clone(),
            target_position: completing.target_position,
        };
        if self
            .move_task(input, false, InProject::Named(project_id.clone()))
            .await
        {
            if project_id.is_some() && self.is_open(project_id.as_deref()) {
                self.set(|state| state.recently_archived_id = Some(task_id.to_owned()));
            }
            let archived = Toast::new(
                ToastVariant::Success,
                t!("Task completed"),
                t!(
                    "\"{taskTitle}\" is archived.",
                    taskTitle = &completing.task.title
                ),
            );
            self.window()
                .add_toast(archived.opening(ToastTask::new(project_id, task_id)));
        }
        self.set(|state| state.remove_completing_task_id(task_id));
        self.set(|state| state.drop_gate(task_id));
    }
}
