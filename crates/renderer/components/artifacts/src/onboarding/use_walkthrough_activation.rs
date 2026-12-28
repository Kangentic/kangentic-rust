use kangentic_ui_common::page::next_frame;

use super::walkthrough_steps::WalkthroughStepDefinition;
use crate::app::{ArtifactsApp, use_artifacts_app};

/// What a step opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepOpens {
    /// The project's settings, on this tab.
    ProjectSettings(&'static str),
    /// The board manager, on this column.
    BoardManager(Option<String>),
    NewTask,
    Nothing,
}

/// Starts a step on the screen it is about.
#[derive(Clone, PartialEq)]
pub struct WalkthroughActivation(ArtifactsApp);

impl WalkthroughActivation {
    #[must_use]
    pub const fn new(app: ArtifactsApp) -> Self {
        Self(app)
    }

    /// Closes whatever a step may have opened.
    pub fn close_step_surfaces(&self) {
        let app = &self.0;
        app.configs.set_settings_open(false);
        app.board.set(|board| board.close_board_manager());
        app.board.set(|board| board.dismiss_new_task());
    }

    pub fn start_step(&self, step: &WalkthroughStepDefinition) {
        self.close_step_surfaces();
        let app = &self.0;
        app.configs
            .set(|configs| configs.set_walkthrough_step(Some(step.key)));
        let swimlanes = app.board.get().swimlanes.clone();
        let lane = app.elsewhere.auto_spawn_lane(&swimlanes);
        match step.opens(&swimlanes, lane.as_deref()) {
            StepOpens::ProjectSettings(tab) => {
                let project = app.projects.get().current_project.clone();
                let named =
                    project.filter(|project| !project.path.is_empty() && !project.name.is_empty());
                if let Some(project) = named {
                    let configs = app.configs.clone();
                    // The panel closed a moment ago, and would not open again in the same frame.
                    next_frame(move || {
                        configs.open_project_settings(&project.path, &project.name, Some(tab))
                    });
                }
            }
            StepOpens::BoardManager(lane) => {
                app.board
                    .set(|board| board.open_board_manager(lane.as_deref()));
            }
            StepOpens::NewTask => {
                app.board.set(|board| board.request_new_task());
            }
            StepOpens::Nothing => {}
        }
    }
}

/// [`WalkthroughActivation`] for one component.
#[must_use]
pub fn use_walkthrough_activation() -> WalkthroughActivation {
    WalkthroughActivation::new(use_artifacts_app())
}
