//! The board's columns and its profiles.

use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_i18n::t;
use kangentic_shared_types::{
    BoardProfile, Number, Swimlane, SwimlaneCreateInput, SwimlaneUpdateInput,
};

use super::Board;
use super::structural_sharing::keep_if_same_json;
use crate::Shared;
use crate::flow::Running;
use crate::window::InProject;

impl Board {
    /// Whether a saved column may show. When its project is not open, what is kept of that one is out of date.
    fn may_publish_columns(&self, project_id: Option<&str>) -> bool {
        let is_open = self.is_open(project_id);
        if !is_open {
            self.invalidate(project_id);
        }
        is_open
    }

    pub fn load_board_profiles(&self) -> Running<()> {
        let board = self.clone();
        self.start(async move {
            let project_id = board.window().current_project_id();
            // When it fails, the last list stays.
            let Ok(profiles) = board.window().board_profiles(project_id.as_deref()).await else {
                return;
            };
            if board.is_open(project_id.as_deref()) {
                board.set(|state| {
                    state.board_profiles = keep_if_same_json(&state.board_profiles, profiles);
                    state.board_profiles_loaded = true;
                });
            }
        })
    }

    /// Saves the whole list of profiles, and says whether that worked. The user hears of it when it did not.
    pub fn save_board_profiles(
        &self,
        profiles: Vec<BoardProfile>,
        project: InProject,
    ) -> Running<bool> {
        let board = self.clone();
        self.start(async move {
            let project_id = board.project_id(project);
            let project_id = project_id.as_deref();
            let drop_kept_copy = || {
                if !board.is_open(project_id) {
                    board.invalidate(project_id);
                }
            };
            if board.is_open(project_id) {
                board.set(|state| state.board_profiles = Shared::new(profiles.clone()));
            }
            match board
                .window()
                .set_board_profiles(&profiles, project_id)
                .await
            {
                Ok(()) => {
                    drop_kept_copy();
                    true
                }
                Err(error) => {
                    if board.is_open(project_id) {
                        board.load_board_profiles().await;
                    }
                    drop_kept_copy();
                    board
                        .window()
                        .toast_failure(t!("Couldn't save profiles"), &error, None);
                    false
                }
            }
        })
    }

    pub fn create_swimlane(
        &self,
        input: SwimlaneCreateInput,
        project: InProject,
    ) -> Running<Result<Shared<Swimlane>, CaughtError>> {
        let board = self.clone();
        self.start(async move {
            let project_id = board.project_id(project);
            let project_id = project_id.as_deref();
            let swimlane = Shared::new(board.window().create_swimlane(&input, project_id).await?);
            if board.may_publish_columns(project_id) {
                board.set(|state| state.swimlanes.change(|lanes| lanes.push(swimlane.clone())));
            }
            Ok(swimlane)
        })
    }

    pub fn update_swimlane(
        &self,
        input: SwimlaneUpdateInput,
        project: InProject,
    ) -> Running<Result<Shared<Swimlane>, CaughtError>> {
        let board = self.clone();
        self.start(async move {
            let project_id = board.project_id(project);
            let project_id = project_id.as_deref();
            let swimlane = Shared::new(board.window().update_swimlane(&input, project_id).await?);
            if board.may_publish_columns(project_id) {
                board.set(|state| {
                    state.swimlanes.change(|lanes| {
                        for lane in lanes.iter_mut().filter(|lane| lane.id == swimlane.id) {
                            *lane = swimlane.clone();
                        }
                    });
                });
            }
            Ok(swimlane)
        })
    }

    pub fn delete_swimlane(
        &self,
        swimlane_id: &str,
        project: InProject,
    ) -> Running<Result<(), CaughtError>> {
        let (board, swimlane_id) = (self.clone(), swimlane_id.to_owned());
        self.start(async move {
            let project_id = board.project_id(project);
            let project_id = project_id.as_deref();
            board
                .window()
                .delete_swimlane(&swimlane_id, project_id)
                .await?;
            if board.may_publish_columns(project_id) {
                board.set(|state| {
                    state
                        .swimlanes
                        .change(|lanes| lanes.retain(|lane| lane.id != swimlane_id));
                });
                board.load_board_profiles().await;
            }
            Ok(())
        })
    }

    /// Puts the columns of one board in this order. Those of the other boards keep their places in the list, and
    /// an id of no column is left out.
    pub fn reorder_swimlanes(&self, swimlane_ids: Vec<String>, project: InProject) -> Running<()> {
        let board = self.clone();
        self.start(async move {
            let project_id = board.project_id(project);
            let project_id = project_id.as_deref();
            if board.is_open(project_id) {
                board.set(|state| {
                    let placed = swimlane_ids.iter().enumerate().filter_map(|(index, id)| {
                        let lane = state.swimlanes.iter().find(|lane| lane.id == *id)?;
                        Some(lane.with(|lane| lane.position = Number::from(index)))
                    });
                    let placed: Vec<Shared<Swimlane>> = placed.collect();
                    let mut in_order = placed.iter();
                    let lanes = state.swimlanes.iter().map(|lane| {
                        let moves = placed.iter().any(|placed| placed.id == lane.id);
                        let next = moves.then(|| in_order.next()).flatten();
                        next.unwrap_or(lane).clone()
                    });
                    let lanes = lanes.collect();
                    state.swimlanes = Shared::new(lanes);
                });
            }
            let saved = board
                .window()
                .reorder_swimlanes(&swimlane_ids, project_id)
                .await;
            let may_publish = board.may_publish_columns(project_id);
            if let Err(error) = saved {
                if may_publish {
                    board.load_board().await;
                }
                board
                    .window()
                    .toast_failure(t!("Couldn't reorder columns"), &error, None);
            }
        })
    }
}
