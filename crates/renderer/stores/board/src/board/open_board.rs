//! Which of the project's boards is on the screen (`open-board-slice.ts`).
//!
//! The store holds the columns and tasks of every board, and a screen of one board reads the lists here. So
//! opening another board changes one field: nothing loads, and no window or terminal is made anew.

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

use indexmap::{IndexMap, IndexSet};
use kangentic_shared_types::{Number, Swimlane, Task};

use super::Board;
use super::lane_pins::LanePin;
use super::state::{BoardState, BoardView};
use crate::{Ids, Rows, Shared};

/// The last result of a question, which stays the same value until what it was made of changes. Without it each
/// change of the store would hand every reader a new list, and draw it again.
struct Remembered<Inputs, Answer>(RefCell<Option<(Inputs, Answer)>>);

impl<Inputs, Answer> Default for Remembered<Inputs, Answer> {
    fn default() -> Self {
        Self(RefCell::default())
    }
}

impl<Inputs: PartialEq, Answer: Clone> Remembered<Inputs, Answer> {
    /// `make` gets the answer of before.
    fn of(&self, inputs: Inputs, make: impl FnOnce(&Inputs, Option<&Answer>) -> Answer) -> Answer {
        let mut last = self.0.borrow_mut();
        if let Some((known, answer)) = &*last
            && *known == inputs
        {
            return answer.clone();
        }
        let answer = make(&inputs, last.as_ref().map(|(_, answer)| answer));
        *last = Some((inputs, answer.clone()));
        answer
    }
}

type Pins = Shared<IndexMap<String, LanePin>>;
type OfBoard<Row, Answer> = Remembered<(Rows<Row>, Option<String>), Answer>;

#[derive(Default)]
struct Lists {
    lanes: OfBoard<Swimlane, Rows<Swimlane>>,
    other_lane_ids: OfBoard<Swimlane, Ids>,
    tasks: Remembered<(Rows<Task>, Ids, Pins), Rows<Task>>,
    other_task_ids: Remembered<(Rows<Task>, Ids, Pins), Ids>,
    archived_tasks: Remembered<(Rows<Task>, Ids), Rows<Task>>,
}

/// The lists of the open board that were made last. They follow from the rest of the state, so they are never a
/// change of it, and every copy of the state has the same ones.
#[derive(Clone, Default)]
pub struct OpenBoardLists(Rc<Lists>);

impl PartialEq for OpenBoardLists {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl fmt::Debug for OpenBoardLists {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("OpenBoardLists")
    }
}

/// The same list when nothing is left out, which is every time in a project with one board.
fn keep_all_or_some<T>(rows: &Rows<T>, keep: impl Fn(&T) -> bool) -> Rows<T> {
    if rows.iter().all(|row| keep(row)) {
        return rows.clone();
    }
    Shared::new(rows.iter().filter(|row| keep(row)).cloned().collect())
}

/// The columns of the board that this column is on. One that is not among them gives them all.
#[must_use]
pub fn lanes_on_same_board(lanes: &Rows<Swimlane>, lane_id: &str) -> Rows<Swimlane> {
    let known = lanes.iter().find(|lane| lane.id == lane_id);
    keep_all_or_some(lanes, |lane| {
        known.is_none_or(|known| lane.board_id == known.board_id)
    })
}

/// Whether a task is on another board than the open one. One that is being moved counts for the board it was
/// dropped on, so a list from before the move cannot put its card back. A task in a column nobody knows stays.
fn is_elsewhere(task: &Task, other_lanes: &IndexSet<String>, pins: &Pins) -> bool {
    let lane_id = pins.get(&task.id).map(|pin| &pin.lane_id);
    other_lanes.contains(lane_id.unwrap_or(&task.swimlane_id))
}

impl BoardState {
    /// The open board: the one asked for while it exists, else the first one. `None` before the columns load.
    #[must_use]
    pub fn open_board(&self) -> Option<&str> {
        let asked_for = self.open_board_id.as_deref();
        asked_for
            .filter(|board_id| self.swimlanes.iter().any(|lane| lane.board_id == *board_id))
            .or_else(|| self.swimlanes.first().map(|lane| lane.board_id.as_str()))
    }

    /// The columns of the open board.
    #[must_use]
    pub fn open_lanes(&self) -> Rows<Swimlane> {
        let inputs = (self.swimlanes.clone(), self.open_board().map(str::to_owned));
        self.open_board_lists
            .0
            .lanes
            .of(inputs, |(lanes, board), _| {
                keep_all_or_some(lanes, |lane| Some(&lane.board_id) == board.as_ref())
            })
    }

    fn other_lane_ids(&self) -> Ids {
        let inputs = (self.swimlanes.clone(), self.open_board().map(str::to_owned));
        let lists = &self.open_board_lists.0;
        lists.other_lane_ids.of(inputs, |(lanes, board), _| {
            let elsewhere = lanes
                .iter()
                .filter(|lane| Some(&lane.board_id) != board.as_ref());
            Shared::new(elsewhere.map(|lane| lane.id.clone()).collect())
        })
    }

    fn tasks_and_places(&self) -> (Rows<Task>, Ids, Pins) {
        let tasks = self.tasks.clone();
        (tasks, self.other_lane_ids(), self.lane_pins.clone())
    }

    /// The tasks of the open board that are not in Done.
    #[must_use]
    pub fn open_tasks(&self) -> Rows<Task> {
        let inputs = self.tasks_and_places();
        let lists = &self.open_board_lists.0;
        lists.tasks.of(inputs, |(tasks, other_lanes, pins), _| {
            keep_all_or_some(tasks, |task| !is_elsewhere(task, other_lanes, pins))
        })
    }

    /// The tasks of the project's other boards, whose terminals have no tab in the bottom panel. It is another
    /// value only when it holds other tasks, because the whole app reads it.
    #[must_use]
    pub fn other_board_task_ids(&self) -> Ids {
        let inputs = self.tasks_and_places();
        let lists = &self.open_board_lists.0;
        lists
            .other_task_ids
            .of(inputs, |(tasks, other_lanes, pins), before| {
                let elsewhere = tasks
                    .iter()
                    .filter(|task| is_elsewhere(task, other_lanes, pins));
                let ids: IndexSet<String> = elsewhere.map(|task| task.id.clone()).collect();
                match before {
                    // Two sets are equal in any order.
                    Some(before) if **before == ids => before.clone(),
                    _ => Shared::new(ids),
                }
            })
    }

    /// The open board's tasks in Done, of those that are loaded.
    #[must_use]
    pub fn open_archived_tasks(&self) -> Rows<Task> {
        let inputs = (self.archived_tasks.clone(), self.other_lane_ids());
        let lists = &self.open_board_lists.0;
        lists.archived_tasks.of(inputs, |(tasks, other_lanes), _| {
            keep_all_or_some(tasks, |task| !other_lanes.contains(&task.swimlane_id))
        })
    }

    /// How many tasks the open board has in Done, with those that are not loaded.
    #[must_use]
    pub fn open_archived_count(&self) -> Number {
        let Some(board_id) = self.open_board() else {
            return self.archived_total_count;
        };
        if self.other_lane_ids().is_empty() {
            return self.archived_total_count;
        }
        let older = self.older_count_by_board.get(board_id).copied();
        Number::from(self.open_archived_tasks().len()) + older.unwrap_or(Number::ZERO)
    }

    /// The board a loaded task is on.
    fn board_of_task(&self, task_id: &str) -> Option<&str> {
        let mut loaded = self.tasks.iter().chain(self.archived_tasks.iter());
        let task = loaded.find(|task| task.id == task_id)?;
        let mut lanes = self.swimlanes.iter();
        let lane = lanes.find(|lane| lane.id == task.swimlane_id)?;
        Some(lane.board_id.as_str())
    }
}

impl Board {
    /// Shows a board of the open project, in place of the backlog when that is up.
    pub fn show_board(&self, board_id: &str) {
        self.save_open_board(board_id);
        self.set(|state| {
            state.open_board_id = Some(board_id.to_owned());
            state.active_view = BoardView::Board;
        });
    }

    /// Shows the board of a loaded task, under whatever is up. Nothing changes when it is the open one.
    pub fn show_board_of_task(&self, task_id: &str) {
        let state = self.get();
        let board_id = state.board_of_task(task_id).filter(|id| !id.is_empty());
        let Some(board_id) = board_id.filter(|id| state.open_board() != Some(id)) else {
            return;
        };
        self.save_open_board(board_id);
        self.set(|state| state.open_board_id = Some(board_id.to_owned()));
    }

    /// The next start of the project shows it too.
    fn save_open_board(&self, board_id: &str) {
        if let Some(project_id) = self.window().current_project_id() {
            self.window().save_open_board(&project_id, board_id);
        }
    }
}
