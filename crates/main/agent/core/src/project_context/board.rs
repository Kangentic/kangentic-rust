//! What follows when an agent changes the board itself: its columns, prompts and backlog.

use indexmap::IndexMap;
use kangentic_agent_commands::CommandError;
use kangentic_agent_commands::app::{Columns, Prompts};
use kangentic_protocol::events::event::BoardChange;
use kangentic_shared_types::ipc::{
    BACKLOG_CHANGED_BY_AGENT, BACKLOG_LABEL_COLORS_CHANGED, SWIMLANE_UPDATED_BY_AGENT,
};
use kangentic_shared_types::{
    BoardPromptChange, BoardPromptChangeResult, BoardPromptFiles, Swimlane,
};

use super::{ContextError, ProjectContext};

impl Prompts for ProjectContext {
    fn files(&self) -> Result<BoardPromptFiles, CommandError> {
        Ok(self.app.files.prompts(&self.project_path))
    }

    fn apply(&self, change: BoardPromptChange) -> Result<BoardPromptChangeResult, CommandError> {
        let changed = self.app.files.change_prompts(&self.project_path, &change);
        Ok(changed.map_err(ContextError::from)?)
    }
}

impl Columns for ProjectContext {
    /// The agents that run hear of it only in the open project: it can start agents, and those make worktrees in a
    /// project nobody looks at.
    fn updated(&self, column: &Swimlane, previous: Option<&Swimlane>) -> Option<String> {
        self.column_changed(column);
        let not_saved = self
            .app
            .files
            .write_board(&self.project_id, &self.project_path);
        // With a limit gone, agents of any project may start.
        self.app.sessions.drain_queue();
        if let Some(previous) = previous.filter(|_| self.is_open()) {
            let agents = &self.app.running_agents;
            agents.column_changed(&self.project_id, previous, column);
        }
        not_saved
    }

    /// A column that stays in a file comes back when the project is opened, so it leaves both.
    fn deleted(&self, column: &Swimlane) -> Option<String> {
        self.column_changed(column);
        let files = &self.app.files;
        files.remove_local_column(&self.project_id, &self.project_path, &column.id);
        files.write_board(&self.project_id, &self.project_path)
    }
}

impl ProjectContext {
    fn column_changed(&self, column: &Swimlane) {
        self.push(SWIMLANE_UPDATED_BY_AGENT, &[&column.id, &column.name]);
        self.board_changed(BoardChange::SwimlaneUpdated, vec![column.id.clone()]);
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
