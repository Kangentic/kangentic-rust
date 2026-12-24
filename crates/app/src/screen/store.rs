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
    /// To another column.
    Move(MoveTask),
    /// To another place in its column.
    Reorder(MoveTask),
    /// For a finished task that is dropped on another column.
    Unarchive(UnarchiveTask),
}

/// A move whose change the core has not sent yet. The answer can come before the change, and after it.
#[derive(Debug, Clone, PartialEq)]
struct Pending {
    number: u32,
    task: String,
    lane: String,
    slot: usize,
    /// What the core was asked for, and what it stores for a move.
    position: Number,
    is_restore: bool,
    is_answered: bool,
}

impl Pending {
    /// Whether one of these is the card as the core stores it for this move.
    fn is_made(&self, tasks: &[Task], columns: &[Swimlane]) -> bool {
        let is_to_done = columns
            .iter()
            .any(|column| column.id == self.lane && is_done(column));
        tasks.iter().any(|task| {
            task.id == self.task
                && task.swimlane_id == self.lane
                && task.archived_at.is_some() == is_to_done
                && (self.is_restore || task.position == self.position)
        })
    }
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
                self.pending
                    .retain(|move_| !move_.is_answered && !move_.is_made(&state.tasks, &state.columns));
                self.state = Some(state);
            }
            Update::Change { change, .. } => {
                self.forget_made(&change);
                if let Some(state) = &mut self.state {
                    state.apply(change);
                }
            }
        }
        self.draw_again();
    }

    /// Takes off the move this change is of. The core makes one move after the other, and each is one change,
    /// so the newer ones are still to come.
    fn forget_made(&mut self, change: &BoardChange) {
        let Some(state) = &self.state else { return };
        let saved = match change {
            BoardChange::Saved(saved) => saved,
            BoardChange::Deleted(id) => {
                self.pending.retain(|move_| move_.task != *id);
                return;
            }
        };
        let mut waiting = self.pending.iter();
        let made = waiting.find(|move_| move_.is_made(saved, &state.columns));
        match made.map(|move_| move_.number) {
            // The change of an answered move that is older came before this one.
            Some(made) => self
                .pending
                .retain(|move_| move_.number > made || (move_.number < made && !move_.is_answered)),
            // Somebody else's change. No answered move waits longer than this, so none can stay for good.
            None => self.pending.retain(|move_| !move_.is_answered),
        }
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
        let is_reorder = from.id == to.id;
        // Within its column the original sends the place in the list, and between columns the stored
        // position of the card there. The two differ in a column whose positions have holes.
        let position = if is_finished {
            index(restore_position(&others, task, slot, None))
        } else if is_reorder {
            index(slot)
        } else {
            raw_drop_position(&others, slot)
        };
        let ask = if is_finished {
            Ask::Unarchive(UnarchiveTask {
                input: TaskUnarchiveInput {
                    id: task.to_owned(),
                    target_swimlane_id: lane.to_owned(),
                    position: Some(position),
                },
                project_id: self.project_id(),
            })
        } else {
            let ask = MoveTask {
                input: TaskMoveInput {
                    task_id: task.to_owned(),
                    target_swimlane_id: lane.to_owned(),
                    target_position: Some(position),
                },
                project_id: self.project_id(),
            };
            if is_reorder {
                Ask::Reorder(ask)
            } else {
                Ask::Move(ask)
            }
        };
        self.last_number += 1;
        self.pending.push(Pending {
            number: self.last_number,
            task: task.to_owned(),
            lane: lane.to_owned(),
            slot,
            position,
            is_restore: is_finished,
            is_answered: false,
        });
        self.draw_again();
        Some((self.last_number, ask))
    }

    /// Says whether a newer move of the same card took this one's place. The original is silent about a
    /// failure then.
    pub fn answered(&mut self, number: u32, answer: &Result<(), Failure>) -> bool {
        let Some(move_) = self.pending.iter_mut().find(|move_| move_.number == number) else {
            return false;
        };
        move_.is_answered = true;
        let task = move_.task.clone();
        if answer.is_err() {
            self.pending.retain(|move_| move_.number != number);
        }
        self.draw_again();
        let mut waiting = self.pending.iter();
        waiting.any(|move_| move_.task == task && move_.number > number)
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
            sort(&mut lane.cards);
            lane.finished
                .sort_by(|one, other| other.archived_at.cmp(&one.archived_at));
        }
        for move_ in &self.pending {
            place(&mut lanes, move_);
        }
        self.lanes = lanes;
    }
}

fn index(place: usize) -> Number {
    Number::new(f64::from(u32::try_from(place).unwrap_or(u32::MAX)))
}

fn sort(cards: &mut [Rc<Task>]) {
    cards.sort_by(|one, other| one.position.get().total_cmp(&other.position.get()));
}

/// Puts the card where it was dropped, and gives the cards of both columns the positions that `moveTask`,
/// `reorderTaskInColumn` and `unarchiveTask` of the original give them. The next drop asks for one of these.
fn place(lanes: &mut [Lane], move_: &Pending) {
    if !lanes.iter().any(|lane| lane.id == move_.lane) {
        return;
    }
    let Some(from) = lanes.iter_mut().find(|lane| lane.holds(&move_.task)) else {
        return;
    };
    let at = |cards: &[Rc<Task>]| cards.iter().position(|card| card.id == move_.task);
    let (mut card, was_finished) = if let Some(at) = at(&from.cards) {
        (from.cards.remove(at), false)
    } else if let Some(at) = at(&from.finished) {
        (from.finished.remove(at), true)
    } else {
        return;
    };
    let left = card.position;
    let from = from.id.clone();
    let Some(to) = lanes.iter_mut().find(|lane| lane.id == move_.lane) else {
        return;
    };
    if to.is_done {
        // The original takes the card off the board, and leaves the others as they are.
        to.finished.insert(0, card);
        return;
    }
    if from == to.id || was_finished {
        to.cards.insert(move_.slot.min(to.cards.len()), card);
        for (place, card) in to.cards.iter_mut().enumerate() {
            Rc::make_mut(card).position = index(place);
        }
        return;
    }
    let one = Number::new(1.0);
    for card in &mut to.cards {
        if card.position >= move_.position {
            Rc::make_mut(card).position += one;
        }
    }
    Rc::make_mut(&mut card).position = move_.position;
    to.cards.push(card);
    sort(&mut to.cards);
    for lane in lanes.iter_mut().filter(|lane| lane.id == from) {
        for card in &mut lane.cards {
            if card.position > left {
                Rc::make_mut(card).position -= one;
            }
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
            Ask::Move(ask) | Ask::Reorder(ask) => ask.input.target_position,
            Ask::Unarchive(ask) => ask.input.position,
        };
        position.unwrap().get()
    }

    #[test]
    fn a_drop_shows_at_once_and_asks_for_the_position_the_original_would() {
        let mut store = store();
        assert_eq!(cards(&store), ["abc", "x", "z"]);
        let (_, ask) = store.drop_on("c", "todo", 1).unwrap();
        assert!(matches!(ask, Ask::Reorder(_)));
        assert_eq!((position(ask), cards(&store)[0].as_str()), (1.0, "acb"));
        let (_, ask) = store.drop_on("a", "doing", 0).unwrap();
        assert_eq!((position(ask), cards(&store)[1].as_str()), (5.0, "ax"));
        // `x` made room for `a`, as in `moveTask`, so the place after it is 7.
        let (_, ask) = store.drop_on("b", "doing", 2).unwrap();
        assert_eq!((position(ask), cards(&store)[1].as_str()), (7.0, "axb"));
        let (_, ask) = store.drop_on("z", "doing", 1).unwrap();
        assert!(matches!(ask, Ask::Unarchive(_)));
        assert_eq!((position(ask), cards(&store)[1].as_str()), (1.0, "azxb"));
        store.drop_on("x", "done", 0).unwrap();
        assert_eq!(cards(&store), ["c", "azb", "x"]);
    }

    #[test]
    fn both_columns_have_their_new_positions_before_the_next_drop() {
        let mut store = store();
        store.drop_on("a", "doing", 1).unwrap();
        // `moveTask` leaves `b` at 3 and `c` at 8.
        let (_, ask) = store.drop_on("x", "todo", 1).unwrap();
        assert_eq!((position(ask), cards(&store)[0].as_str()), (8.0, "bxc"));
        store.drop_on("a", "todo", 0).unwrap();
        // The first card in an empty column is at 0, and one dropped above it goes there.
        store.drop_on("c", "doing", 0).unwrap();
        let (_, ask) = store.drop_on("b", "doing", 0).unwrap();
        assert_eq!((position(ask), cards(&store)[1].as_str()), (0.0, "bc"));
    }

    #[test]
    fn a_change_takes_off_its_own_move_and_no_other() {
        let mut store = store();
        let (first, _) = store.drop_on("a", "doing", 0).unwrap();
        let (second, _) = store.drop_on("b", "doing", 0).unwrap();
        assert_eq!(cards(&store), ["c", "bax", "z"]);
        store.answered(first, &Ok(()));
        store.answered(second, &Ok(()));
        // `b` is in the first change too, because its column closed up.
        store.hear(saved(vec![
            read(task("a", "doing", 5.0)),
            read(task("x", "doing", 6.0)),
            read(task("b", "todo", 3.0)),
            read(task("c", "todo", 8.0)),
        ]));
        assert_eq!(cards(&store), ["c", "bax", "z"], "b does not jump back");
        store.hear(saved(vec![
            read(task("b", "doing", 5.0)),
            read(task("a", "doing", 6.0)),
            read(task("x", "doing", 7.0)),
            read(task("c", "todo", 7.0)),
        ]));
        assert_eq!(cards(&store), ["c", "bax", "z"]);
        assert!(store.pending.is_empty());
    }

    #[test]
    fn a_whole_state_that_has_the_move_is_not_moved_again() {
        let mut store = store();
        store.drop_on("a", "doing", 0).unwrap();
        let mut state = store.state.clone().unwrap();
        state.apply(BoardChange::Saved(vec![
            read(task("a", "doing", 5.0)),
            read(task("x", "doing", 6.0)),
        ]));
        store.hear(whole(state));
        assert!(store.pending.is_empty());
        assert_eq!(cards(&store), ["bc", "ax", "z"]);
    }

    #[test]
    fn a_failure_is_not_told_when_a_newer_move_took_its_place() {
        let mut store = store();
        let refused = Err(Failure::new("Error", "no"));
        let (first, _) = store.drop_on("a", "doing", 0).unwrap();
        let (second, _) = store.drop_on("a", "todo", 2).unwrap();
        assert!(store.answered(first, &refused));
        assert!(!store.answered(second, &refused));
        assert_eq!(cards(&store), ["abc", "x", "z"]);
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
            // Another window put `x` below it meanwhile, so the core says something else than this one showed.
            let change = saved(vec![read(task("a", "doing", 6.0)), read(task("x", "doing", 7.0))]);
            if answer_first {
                store.answered(number, &Ok(()));
                assert_eq!(cards(&store)[1], "xa", "nothing jumps back in between");
                store.hear(change);
            } else {
                store.hear(change);
                assert_eq!(cards(&store)[1], "ax", "the change counts before the answer");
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
