//! What the board says about the project's `kangentic.json`.

use kangentic_i18n::t;

use super::Board;
use super::state::BoardState;
use crate::Shared;
use crate::flow::Running;
use crate::window::{Toast, ToastVariant};

impl BoardState {
    pub fn set_config_warnings(&mut self, warnings: Vec<String>) {
        self.config_warnings = Shared::new(warnings);
    }

    pub fn dismiss_config_warnings(&mut self) {
        self.config_warnings = Shared::default();
    }

    pub fn dismiss_config_change(&mut self) {
        self.pending_config_change = None;
    }
}

impl Board {
    /// Takes the warnings of a project that just opened, unless another one is open by now.
    pub fn receive_open_config_warnings(&self, project_id: &str, warnings: Vec<String>) {
        if self.is_open(Some(project_id)) {
            self.set(|state| state.set_config_warnings(warnings));
        }
    }

    pub fn fetch_open_config_warnings(&self, project_id: &str) -> Running<()> {
        let (board, project_id) = (self.clone(), project_id.to_owned());
        self.start(async move {
            if let Ok(warnings) = board.window().last_config_warnings(&project_id).await {
                board.receive_open_config_warnings(&project_id, warnings);
            }
        })
    }

    /// Takes over what changed in the file, and opens its project first when another one is open.
    pub fn apply_config_change(&self) -> Running<()> {
        let board = self.clone();
        self.start(async move {
            let changed = board.get().pending_config_change.clone();
            let Some(project_id) = changed.filter(|id| !id.is_empty()) else {
                return;
            };
            board.set(BoardState::dismiss_config_change);
            let window = board.window();
            if !board.is_open(Some(&project_id)) && !window.open_project(&project_id).await {
                return;
            }
            let warnings = match window.apply_board_config(&project_id).await {
                Ok(warnings) => warnings,
                Err(error) => {
                    window.toast_failure(t!("Couldn't apply kangentic.json"), &error, None);
                    return;
                }
            };
            board.set(|state| state.set_config_warnings(warnings.clone()));
            for warning in warnings {
                window.add_toast(Toast::new(
                    ToastVariant::Warning,
                    t!("kangentic.json warning"),
                    warning,
                ));
            }
            board.load_board().await;
        })
    }
}
