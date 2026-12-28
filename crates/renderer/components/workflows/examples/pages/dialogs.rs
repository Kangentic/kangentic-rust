//! What the form of a new task needs: the app of the dialogs' own tests, with what the stores of the walk hold.

use kangentic_ui_board::board_page::BoardPage;
use kangentic_ui_stores_board::screen::Screens;
use serde_json::Value;

use shared::FakeApp;

// Its `ReportedError` has these, and the styles are made for what `src` and `examples` name:
// py-px leading-[18px] [overflow-wrap:anywhere]
#[expect(
    clippy::unwrap_used,
    reason = "the app of the dialogs' tests, where data that does not read stops the page"
)]
#[path = "../../../dialogs/forms/tests/shared/mod.rs"]
mod shared;

#[derive(Clone)]
pub struct WalkDialogs {
    pub app: FakeApp,
}

impl WalkDialogs {
    pub fn new(page: &BoardPage, answers: &Value) -> Self {
        let screens = Screens::here();
        let dialogs = Self {
            app: FakeApp::new(Box::new(move |work| screens.spawn(work))),
        };
        dialogs.answer(answers);
        dialogs.follow(page);
        dialogs
    }

    pub fn provide(&self) {
        self.app.provide();
    }

    /// Says to it what the walk says to the page.
    pub fn answer(&self, answers: &Value) {
        for (name, says) in answers.as_object().into_iter().flatten() {
            if let Some(answer) = says.get("ok") {
                self.app.window.answer(name.as_str(), answer.clone());
            } else if let Some(message) = says["error"].as_str() {
                self.app.window.fail(name.as_str(), message);
            }
        }
    }

    /// Its stores are its own, so they take what the page's hold.
    pub fn follow(&self, page: &BoardPage) {
        let own = &self.app.app;
        let (projects, board, configs) =
            (page.projects.get(), page.board.get(), page.configs.get());
        own.projects.set(|state| {
            state.projects = projects.projects.clone();
            state.current_project = projects.current_project.clone();
        });
        own.board.set(|state| {
            state.swimlanes = board.swimlanes.clone();
            state.tasks = board.tasks.clone();
            state.board_profiles = board.board_profiles.clone();
        });
        own.configs.set(|state| {
            state.config = configs.config.clone();
            state.global_config = configs.global_config.clone();
            state.agent_list = configs.agent_list.clone();
            state.agent_list_loaded = configs.agent_list_loaded;
        });
    }
}
