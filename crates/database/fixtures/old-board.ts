// The tables of a project's database as the app made them on 2026-03-25, long before 0.74.0. A board
// that old and updated since has columns in another order, and one index under its old name.
export const OLD_BOARD_TABLES = `
CREATE TABLE swimlanes (
      id TEXT PRIMARY KEY,
      name TEXT NOT NULL,
      role TEXT,
      position INTEGER NOT NULL,
      color TEXT NOT NULL DEFAULT '#3b82f6',
      icon TEXT DEFAULT NULL,
      is_archived INTEGER NOT NULL DEFAULT 0,
      permission_mode TEXT DEFAULT NULL,
      auto_spawn INTEGER NOT NULL DEFAULT 1,
      auto_command TEXT DEFAULT NULL,
      created_at TEXT NOT NULL
    , plan_exit_target_id TEXT DEFAULT NULL, is_ghost INTEGER NOT NULL DEFAULT 0);
CREATE TABLE tasks (
      id TEXT PRIMARY KEY,
      title TEXT NOT NULL,
      description TEXT NOT NULL DEFAULT '',
      swimlane_id TEXT NOT NULL REFERENCES swimlanes(id),
      position INTEGER NOT NULL,
      agent TEXT,
      session_id TEXT,
      worktree_path TEXT,
      branch_name TEXT,
      pr_number INTEGER,
      pr_url TEXT,
      created_at TEXT NOT NULL,
      updated_at TEXT NOT NULL
    , archived_at TEXT DEFAULT NULL, base_branch TEXT DEFAULT NULL, use_worktree INTEGER DEFAULT NULL, display_id INTEGER DEFAULT NULL, labels TEXT NOT NULL DEFAULT '[]', priority INTEGER NOT NULL DEFAULT 0);
CREATE INDEX idx_tasks_swimlane_position ON tasks(swimlane_id, position);
CREATE TABLE actions (
      id TEXT PRIMARY KEY,
      name TEXT NOT NULL,
      type TEXT NOT NULL,
      config_json TEXT NOT NULL DEFAULT '{}',
      created_at TEXT NOT NULL
    );
CREATE TABLE swimlane_transitions (
      id TEXT PRIMARY KEY,
      from_swimlane_id TEXT NOT NULL,
      to_swimlane_id TEXT NOT NULL REFERENCES swimlanes(id),
      action_id TEXT NOT NULL REFERENCES actions(id),
      execution_order INTEGER NOT NULL DEFAULT 0
    );
CREATE INDEX idx_transitions_from_to ON swimlane_transitions(from_swimlane_id, to_swimlane_id);
CREATE TABLE sessions (
      id TEXT PRIMARY KEY,
      task_id TEXT NOT NULL REFERENCES tasks(id),
      session_type TEXT NOT NULL,
      claude_session_id TEXT,
      command TEXT NOT NULL,
      cwd TEXT NOT NULL,
      permission_mode TEXT,
      prompt TEXT,
      status TEXT NOT NULL DEFAULT 'running',
      exit_code INTEGER,
      started_at TEXT NOT NULL,
      suspended_at TEXT,
      exited_at TEXT
    , suspended_by TEXT DEFAULT NULL, total_cost_usd REAL DEFAULT NULL, total_input_tokens INTEGER DEFAULT NULL, total_output_tokens INTEGER DEFAULT NULL, model_id TEXT DEFAULT NULL, model_display_name TEXT DEFAULT NULL, total_duration_ms INTEGER DEFAULT NULL, tool_call_count INTEGER DEFAULT NULL, lines_added INTEGER DEFAULT NULL, lines_removed INTEGER DEFAULT NULL, files_changed INTEGER DEFAULT NULL);
CREATE TABLE task_attachments (
        id TEXT PRIMARY KEY,
        task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
        filename TEXT NOT NULL,
        file_path TEXT NOT NULL,
        media_type TEXT NOT NULL,
        size_bytes INTEGER NOT NULL,
        created_at TEXT NOT NULL
      );
CREATE INDEX idx_task_attachments_task_id ON task_attachments(task_id);
CREATE TABLE backlog_items (
        id TEXT PRIMARY KEY,
        title TEXT NOT NULL,
        description TEXT NOT NULL DEFAULT '',
        priority INTEGER NOT NULL DEFAULT 0,
        labels TEXT NOT NULL DEFAULT '[]',
        position INTEGER NOT NULL,
        external_id TEXT DEFAULT NULL,
        external_source TEXT DEFAULT NULL,
        external_url TEXT DEFAULT NULL,
        sync_status TEXT DEFAULT NULL,
        attachment_count INTEGER NOT NULL DEFAULT 0,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
      , assignee TEXT DEFAULT NULL, due_date TEXT DEFAULT NULL, item_type TEXT DEFAULT NULL, external_metadata TEXT DEFAULT NULL);
CREATE INDEX idx_backlog_position ON backlog_items(position);
CREATE INDEX idx_backlog_external ON backlog_items(external_source, external_id);
CREATE TABLE backlog_attachments (
        id TEXT PRIMARY KEY,
        backlog_item_id TEXT NOT NULL REFERENCES backlog_items(id) ON DELETE CASCADE,
        filename TEXT NOT NULL,
        file_path TEXT NOT NULL,
        media_type TEXT NOT NULL,
        size_bytes INTEGER NOT NULL,
        created_at TEXT NOT NULL
      );
CREATE INDEX idx_backlog_attachments_item_id ON backlog_attachments(backlog_item_id);
CREATE UNIQUE INDEX idx_tasks_display_id ON tasks(display_id);
`;
