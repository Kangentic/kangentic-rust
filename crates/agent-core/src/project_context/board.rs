//! What follows when an agent changes the board itself: its columns, profiles, prompts and backlog.

use indexmap::IndexMap;
use kangentic_app_config::config::Values;
use kangentic_mobile_protocol::events::event::BoardChange;
use kangentic_shared_types::ipc::{
    BACKLOG_CHANGED_BY_AGENT, BACKLOG_LABEL_COLORS_CHANGED, BOARD_CONFIG_BOARD_PROFILES_CHANGED,
    SWIMLANE_UPDATED_BY_AGENT,
};
use kangentic_shared_types::{BoardPromptChange, BoardPromptChangeResult, BoardPromptFiles, Swimlane};

use super::{ContextError, ProjectContext};

impl ProjectContext {
    /// `getBoardProfiles`: of this project, whichever is open.
    #[must_use]
    pub fn board_profiles(&self) -> Vec<Values> {
        self.app.files.board_profiles(&self.project_path)
    }

    /// `setBoardProfiles`. The agents that run hear of it only in the open project, like the owner's own save.
    ///
    /// # Errors
    /// When the board's file cannot be read or written. Nobody hears of it then.
    pub fn set_board_profiles(&self, profiles: Vec<Values>) -> Result<(), ContextError> {
        let files = &self.app.files;
        let previous = files.board_profiles(&self.project_path);
        files.set_board_profiles(profiles.clone(), &self.project_path)?;
        self.push(BOARD_CONFIG_BOARD_PROFILES_CHANGED, &[]);
        if self.is_open() {
            let agents = &self.app.running_agents;
            agents.profiles_changed(&previous, &profiles, &self.project_id);
        }
        Ok(())
    }

    /// `getBoardPromptFiles`
    #[must_use]
    pub fn board_prompts(&self) -> BoardPromptFiles {
        self.app.files.prompts(&self.project_path)
    }

    /// `applyBoardPromptChange`
    ///
    /// # Errors
    /// When a file cannot be written.
    pub fn change_board_prompts(
        &self,
        change: &BoardPromptChange,
    ) -> Result<BoardPromptChangeResult, ContextError> {
        Ok(self.app.files.change_prompts(&self.project_path, change)?)
    }

    fn column_changed(&self, column: &Swimlane) {
        self.push(SWIMLANE_UPDATED_BY_AGENT, &[&column.id, &column.name]);
        self.board_changed(BoardChange::SwimlaneUpdated, vec![column.id.clone()]);
    }

    /// `onSwimlaneUpdated`. `previous` is the column before, when its settings changed. Answers why the board was
    /// not written to its file, or `None` when it was.
    ///
    /// The agents that run hear of it only in the open project: it can start agents, and those make worktrees in a
    /// project nobody looks at.
    #[must_use]
    pub fn column_updated(&self, column: &Swimlane, previous: Option<&Swimlane>) -> Option<String> {
        self.column_changed(column);
        let not_saved = self.app.files.write_board(&self.project_id, &self.project_path);
        // With a limit gone, agents of any project may start.
        self.app.sessions.drain_queue();
        if let Some(previous) = previous.filter(|_| self.is_open()) {
            let agents = &self.app.running_agents;
            agents.column_changed(&self.project_id, previous, column);
        }
        not_saved
    }

    /// `onSwimlaneDeleted`. The answer is the one of [`ProjectContext::column_updated`].
    ///
    /// A column that stays in a file comes back when the project is opened, so it leaves both.
    #[must_use]
    pub fn column_deleted(&self, column: &Swimlane) -> Option<String> {
        self.column_changed(column);
        let files = &self.app.files;
        files.remove_local_column(&self.project_id, &self.project_path, &column.id);
        files.write_board(&self.project_id, &self.project_path)
    }

    /// `onTasksReordered`. The windows hear that the column changed, because a notice about a task names one.
    pub fn tasks_reordered(&self, column: &Swimlane, task_ids: &[String]) {
        self.push(SWIMLANE_UPDATED_BY_AGENT, &[&column.id, &column.name]);
        self.board_changed(BoardChange::TaskUpdated, task_ids.to_vec());
        // The order is the line for the agents of a column with a limit.
        self.app.sessions.drain_queue();
    }

    /// `onBacklogChanged`
    pub fn backlog_changed(&self) {
        self.push(BACKLOG_CHANGED_BY_AGENT, &[]);
        self.board_changed(BoardChange::BacklogChanged, Vec::new());
    }

    /// `onLabelColorsChanged`
    pub fn label_colors_changed(&self, colors: &IndexMap<String, String>) {
        self.app.files.save_label_colors(colors);
        let announcements = &self.app.announcements;
        announcements.send_to_renderer(BACKLOG_LABEL_COLORS_CHANGED, &[]);
    }
}
