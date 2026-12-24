//! What part of the board shows: the page, the filters, the search, and the windows that open over it.

use super::Board;
use super::state::{BoardState, BoardView};
use crate::Shared;

impl BoardState {
    pub fn toggle_priority_filter(&mut self, priority: i64) {
        self.priority_filters.change(|filters| {
            if !filters.shift_remove(&priority) {
                filters.insert(priority);
            }
        });
    }

    pub fn toggle_label_filter(&mut self, label: &str) {
        self.label_filters.change(|filters| {
            if !filters.shift_remove(label) {
                filters.insert(label.to_owned());
            }
        });
    }

    pub fn clear_board_filters(&mut self) {
        self.priority_filters = Shared::default();
        self.label_filters = Shared::default();
    }

    pub fn request_board_search_focus(&mut self) {
        self.board_search_focus_nonce += 1;
    }

    pub fn request_new_task(&mut self) {
        self.new_task_request_nonce = self.newest_new_task_nonce() + 1;
    }

    pub fn dismiss_new_task(&mut self) {
        self.new_task_dismiss_nonce = self.newest_new_task_nonce() + 1;
    }

    fn newest_new_task_nonce(&self) -> u64 {
        self.new_task_request_nonce.max(self.new_task_dismiss_nonce)
    }

    /// Opens the board manager, on a column when there is one.
    pub fn open_board_manager(&mut self, initial_id: Option<&str>) {
        self.board_manager_open = true;
        self.board_manager_initial_id = initial_id.map(str::to_owned);
    }

    pub fn close_board_manager(&mut self) {
        self.board_manager_open = false;
        self.board_manager_initial_id = None;
    }
}

impl Board {
    pub fn set_active_view(&self, view: BoardView) {
        self.set(|state| state.active_view = view);
        if view == BoardView::Backlog {
            self.window().track_feature_used("backlog");
        }
    }
}
