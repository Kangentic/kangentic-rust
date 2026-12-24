//! What the board shows: the state it hears from the core, and on top of it the moves a person just made.
//!
//! A dropped card is in its new place at once. The core saves the move and sends what changed, and from then on
//! that is what shows. A move the core refuses is taken off again.

use std::rc::Rc;

use kangentic_core_link::{Failure, Update};
use kangentic_shared_types::{Number, Project, Swimlane, Task, TaskMoveInput, TaskUnarchiveInput};
use kangentic_ui_helpers_board::board_drop_preview::{raw_drop_position, restore_position};

use crate::messages::{Board, BoardChange, BoardState, MoveTask, UnarchiveTask, is_done};

#[derive(Debug, Clone, PartialEq)]
pub struct Lane {
    pub id: String,
    pub name: String,
    pub color: String,
    pub icon: Option<String>,
    pub is_first: bool,
    pub is_done: bool,
    pub cards: Vec<Rc<Task>>,
    /// Only Done has these, the newest first.
    pub finished: Vec<Rc<Task>>,
}

impl Lane {
    fn of(column: &Swimlane) -> Self {
        Self {
            id: column.id.clone(),
            name: column.name.clone(),
            color: column.color.clone(),
            icon: column.icon.clone(),
            is_first: column.role.as_ref().and_then(|role| role.known())
                == Some(kangentic_shared_types::SwimlaneRole::Todo),
            is_done: is_done(column),
            cards: Vec::new(),
            finished: Vec::new(),
        }
    }

    pub fn holds(&self, task: &str) -> bool {
        self.cards
            .iter()
            .chain(&self.finished)
            .any(|card| card.id == task)
    }
}

/// What to ask the core for after a drop.
#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    Move(MoveTask),
    /// For a finished task that is dropped on another column.
    Unarchive(UnarchiveTask),
}

/// A move the core has not sent yet.
#[derive(Debug, Clone, PartialEq)]
struct Pending {
    number: u32,
    task: String,
    lane: String,
    slot: usize,
    /// The answer can come before the change it made, and after it.
    is_answered: bool,
    is_heard: bool,
}

#[derive(Default)]
pub struct Store {
    state: Option<BoardState>,
    pending: Vec<Pending>,
    last_number: u32,
    lanes: Vec<Lane>,
}

impl Store {
    pub fn lanes(&self) -> &[Lane] {
        &self.lanes
    }

    pub fn is_loaded(&self) -> bool {
        self.state.is_some()
    }

    pub fn project(&self) -> Option<&Project> {
        self.state.as_ref()?.project.as_ref()
    }

    pub fn project_id(&self) -> Option<String> {
        self.project().map(|project| project.id.clone())
    }

    /// Why there is no board.
    pub fn trouble(&self) -> Option<&str> {
        self.state.as_ref()?.trouble.as_deref()
    }

    pub fn task(&self, id: &str) -> Option<&Task> {
        self.state.as_ref()?.tasks.iter().find(|task| task.id == id)
    }

    pub fn lane_of(&self, task: &str) -> Option<&Lane> {
        self.lanes.iter().find(|lane| lane.holds(task))
    }

    pub fn hear(&mut self, update: Update<Board>) {
        match update {
            Update::Whole { state, .. } => {
                // Whole after a lost connection too, and then nothing of before is on its way.
                self.pending.retain(|move_| !move_.is_answered);
                self.state = Some(state);
            }
            Update::Change { change, .. } => {
                for move_ in &mut self.pending {
                    move_.is_heard |= match &change {
                        BoardChange::Saved(tasks) => tasks.iter().any(|task| task.id == move_.task),
                        BoardChange::Deleted(id) => *id == move_.task,
                    };
                }
                self.pending.retain(|move_| !move_.is_answered);
                if let Some(state) = &mut self.state {
                    state.apply(change);
                }
            }
        }
        self.draw_again();
    }

    /// Shows the card in its new place, and returns what to ask the core for with the number of this move.
    ///
    /// `slot` counts the cards of the column without this one. `None` when the drop changes nothing.
    pub fn drop_on(&mut self, task: &str, lane: &str, slot: usize) -> Option<(u32, Ask)> {
        let from = self.lane_of(task)?;
        let to = self.lanes.iter().find(|known| known.id == lane)?;
        let is_finished = from.finished.iter().any(|card| card.id == task);
        if from.id == to.id && (is_finished || from.cards.get(slot).is_some_and(|card| card.id == task)) {
            return None;
        }
        let others: Vec<&Task> = to
            .cards
            .iter()
            .map(|card| &**card)
            .filter(|card| card.id != task)
            .collect();
        let index = |slot: usize| Number::new(f64::from(u32::try_from(slot).unwrap_or(u32::MAX)));
        let ask = if is_finished {
            Ask::Unarchive(UnarchiveTask {
                input: TaskUnarchiveInput {
                    id: task.to_owned(),
                    target_swimlane_id: lane.to_owned(),
                    position: Some(index(restore_position(&others, task, slot, None))),
                },
                project_id: self.project_id(),
            })
        } else {
            // Within its column the original sends the place in the list, and between columns the stored
            // position of the card there. The two differ in a column whose positions have holes.
            let position = if from.id == to.id {
                index(slot)
            } else {
                raw_drop_position(&others, slot)
            };
            Ask::Move(MoveTask {
                input: TaskMoveInput {
                    task_id: task.to_owned(),
                    target_swimlane_id: lane.to_owned(),
                    target_position: Some(position),
                },
                project_id: self.project_id(),
            })
        };
        self.last_number += 1;
        self.pending.push(Pending {
            number: self.last_number,
            task: task.to_owned(),
            lane: lane.to_owned(),
            slot,
            is_answered: false,
            is_heard: false,
        });
        self.draw_again();
        Some((self.last_number, ask))
    }

    pub fn answered(&mut self, number: u32, answer: &Result<(), Failure>) {
        for move_ in self.pending.iter_mut().filter(|move_| move_.number == number) {
            move_.is_answered = true;
        }
        let is_over = answer.is_err();
        self.pending
            .retain(|move_| move_.number != number || !(is_over || move_.is_heard));
        self.draw_again();
    }

    fn draw_again(&mut self) {
        let Some(state) = &self.state else { return };
        let mut lanes: Vec<Lane> = state.columns.iter().map(Lane::of).collect();
        for task in &state.tasks {
            let Some(lane) = lanes.iter_mut().find(|lane| lane.id == task.swimlane_id) else {
                continue;
            };
            let task = Rc::new(task.clone());
            match task.archived_at {
                Some(_) => lane.finished.push(task),
                None => lane.cards.push(task),
            }
        }
        for lane in &mut lanes {
            lane.cards
                .sort_by(|one, other| one.position.get().total_cmp(&other.position.get()));
            lane.finished
                .sort_by(|one, other| other.archived_at.cmp(&one.archived_at));
        }
        for move_ in &self.pending {
            place(&mut lanes, move_);
        }
        self.lanes = lanes;
    }
}

fn place(lanes: &mut [Lane], move_: &Pending) {
    if !lanes.iter().any(|lane| lane.id == move_.lane) {
        return;
    }
    let mut card = None;
    for lane in &mut *lanes {
        for cards in [&mut lane.cards, &mut lane.finished] {
            if let Some(at) = cards.iter().position(|card| card.id == move_.task) {
                card = Some(cards.remove(at));
            }
        }
    }
    let to = lanes.iter_mut().find(|lane| lane.id == move_.lane);
    if let (Some(card), Some(to)) = (card, to) {
        if to.is_done {
            to.finished.insert(0, card);
        } else {
            to.cards.insert(move_.slot.min(to.cards.len()), card);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    /// The core sends an empty field as `null`, and never leaves it out.
    fn with_empty(mut value: Value, names: &str) -> Value {
        for name in names.split_whitespace() {
            value[name] = Value::Null;
        }
        value
    }

    fn task(id: &str, lane: &str, position: f64) -> Value {
        let given = json!({
            "id": id, "display_id": 1, "title": id, "description": "", "issue_links": [], "artifacts": [],
            "swimlane_id": lane, "position": position, "labels": [], "priority": 0,
            "run_mode": "column_settings", "automations_disabled": false, "skipped_swimlane_ids": [],
            "wait_swimlane_ids": [], "attachment_count": 0, "created_at": "", "updated_at": ""
        });
        with_empty(
            given,
            "agent session_id worktree_path worktree_folder worktree_skip_reason branch_name pr_number pr_url
             pr_state pr_merge_readiness pr_head_sha pr_head_branch pr_head_repository pr_maintainer_can_push
             pr_head_local_sha head_sha pushed_branch external_id external_source external_url base_branch
             resolved_base_branch use_worktree model_override effort_override agent_override permission_mode
             auto_command profile_id workflow_id workflow_project_id route_start_swimlane_id
             route_last_swimlane_id canvas_x canvas_y plan_approval auto_command_state auto_command_text
             auto_command_error auto_command_at detail_view_state archived_at",
        )
    }

    fn read(task: Value) -> Task {
        serde_json::from_value(task).unwrap()
    }

    fn column(id: &str, role: Value) -> Value {
        let given = json!({
            "id": id, "name": id, "role": role, "position": 0, "color": "#000", "is_archived": false,
            "is_ghost": false, "auto_spawn": false, "auto_command_mode": "immediate",
            "first_message_enabled": false, "plan_approval": "manual", "handoff_context": false,
            "session_target": "main", "session_spawn_strategy": "fresh", "created_at": ""
        });
        with_empty(
            given,
            "description icon permission_mode auto_command first_message first_message_filter
             first_message_condition plan_exit_target_id agent_override model_override effort_override max_agents",
        )
    }

    /// `a`, `b` and `c` in the first column with holes in their positions, `x` in the second, `z` finished.
    fn store() -> Store {
        let mut finished = task("z", "done", 0.0);
        finished["archived_at"] = json!("2026-01-01T00:00:00.000Z");
        let state = json!({
            "project": null, "trouble": null,
            "columns": [column("todo", json!("todo")), column("doing", Value::Null), column("done", json!("done"))],
            "tasks": [
                task("c", "todo", 9.0), task("a", "todo", 0.0), task("b", "todo", 4.0),
                task("x", "doing", 5.0), finished
            ],
        });
        let mut store = Store::default();
        store.hear(whole(serde_json::from_value(state).unwrap()));
        store
    }

    fn whole(state: BoardState) -> Update<Board> {
        Update::Whole { revision: 1, state }
    }

    fn saved(tasks: Vec<Task>) -> Update<Board> {
        let change = BoardChange::Saved(tasks);
        Update::Change { revision: 2, change }
    }

    fn cards(store: &Store) -> Vec<String> {
        let ids = |cards: &[Rc<Task>]| cards.iter().map(|card| card.id.as_str()).collect::<String>();
        let shown = store.lanes.iter();
        shown
            .map(|lane| ids(&lane.cards) + &ids(&lane.finished))
            .collect()
    }

    fn position(ask: Ask) -> f64 {
        let position = match ask {
            Ask::Move(ask) => ask.input.target_position,
            Ask::Unarchive(ask) => ask.input.position,
        };
        position.unwrap().get()
    }

    #[test]
    fn a_drop_shows_at_once_and_asks_for_the_position_the_original_would() {
        let mut store = store();
        assert_eq!(cards(&store), ["abc", "x", "z"]);
        let (_, ask) = store.drop_on("c", "todo", 1).unwrap();
        assert_eq!((position(ask), cards(&store)[0].as_str()), (1.0, "acb"));
        let (_, ask) = store.drop_on("a", "doing", 0).unwrap();
        assert_eq!((position(ask), cards(&store)[1].as_str()), (5.0, "ax"));
        let (_, ask) = store.drop_on("b", "doing", 2).unwrap();
        assert_eq!((position(ask), cards(&store)[1].as_str()), (6.0, "axb"));
        let (_, ask) = store.drop_on("z", "doing", 1).unwrap();
        assert!(matches!(ask, Ask::Unarchive(_)));
        assert_eq!((position(ask), cards(&store)[1].as_str()), (1.0, "azxb"));
        store.drop_on("x", "done", 0).unwrap();
        assert_eq!(cards(&store), ["c", "azb", "x"]);
    }

    #[test]
    fn a_drop_that_changes_nothing_asks_nothing() {
        let mut store = store();
        assert_eq!(store.drop_on("b", "todo", 1), None);
        assert_eq!(store.drop_on("z", "done", 0), None);
        assert_eq!(store.drop_on("nobody", "todo", 0), None);
    }

    #[test]
    fn a_refused_move_goes_back() {
        let mut store = store();
        let (number, _) = store.drop_on("a", "doing", 0).unwrap();
        store.answered(number, &Err(Failure::new("Error", "no")));
        assert_eq!(cards(&store), ["abc", "x", "z"]);
    }

    #[test]
    fn the_answer_and_the_change_can_come_in_either_order() {
        for answer_first in [true, false] {
            let mut store = store();
            let (number, _) = store.drop_on("a", "doing", 1).unwrap();
            // The core put it first, and not second as the window showed it.
            let change = saved(vec![read(task("a", "doing", 1.0))]);
            if answer_first {
                store.answered(number, &Ok(()));
                assert_eq!(cards(&store)[1], "xa", "nothing jumps back in between");
                store.hear(change);
            } else {
                store.hear(change);
                assert_eq!(cards(&store)[1], "xa");
                store.answered(number, &Ok(()));
            }
            assert_eq!(cards(&store), ["bc", "ax", "z"]);
        }
    }

    #[test]
    fn a_change_to_another_task_leaves_an_unanswered_move_alone() {
        let mut store = store();
        store.drop_on("a", "doing", 0).unwrap();
        store.hear(saved(vec![read(task("n", "todo", 10.0))]));
        assert_eq!(cards(&store), ["bcn", "ax", "z"]);
        let gone = BoardChange::Deleted("a".to_owned());
        store.hear(Update::Change {
            revision: 3,
            change: gone,
        });
        assert_eq!(cards(&store), ["bcn", "x", "z"]);
    }
}
