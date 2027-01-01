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
      auto_command_mode TEXT NOT NULL DEFAULT 'immediate',
      created_at TEXT NOT NULL
    , plan_exit_target_id TEXT DEFAULT NULL, is_ghost INTEGER NOT NULL DEFAULT 0, agent_override TEXT DEFAULT NULL, handoff_context INTEGER NOT NULL DEFAULT 0, model_override TEXT DEFAULT NULL, effort_override TEXT DEFAULT NULL, session_target TEXT NOT NULL DEFAULT 'main', session_spawn_strategy TEXT NOT NULL DEFAULT 'create_or_resume', description TEXT DEFAULT NULL, plan_approval TEXT NOT NULL DEFAULT 'manual', max_agents INTEGER DEFAULT NULL, first_message_enabled INTEGER NOT NULL DEFAULT 1, first_message TEXT DEFAULT NULL, board_id TEXT DEFAULT NULL, first_message_filter TEXT DEFAULT NULL, first_message_condition TEXT DEFAULT NULL);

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
      pr_state TEXT,
      head_sha TEXT,
      created_at TEXT NOT NULL,
      updated_at TEXT NOT NULL
    , archived_at TEXT DEFAULT NULL, base_branch TEXT DEFAULT NULL, pushed_branch TEXT DEFAULT NULL, resolved_base_branch TEXT DEFAULT NULL, use_worktree INTEGER DEFAULT NULL, external_id TEXT DEFAULT NULL, external_source TEXT DEFAULT NULL, external_url TEXT DEFAULT NULL, display_id INTEGER DEFAULT NULL, worktree_folder TEXT DEFAULT NULL, labels TEXT NOT NULL DEFAULT '[]', priority INTEGER NOT NULL DEFAULT 0, detail_view_state TEXT DEFAULT NULL, model_override TEXT DEFAULT NULL, effort_override TEXT DEFAULT NULL, agent_override TEXT DEFAULT NULL, permission_mode TEXT DEFAULT NULL, auto_command TEXT DEFAULT NULL, profile_id TEXT DEFAULT NULL, run_mode TEXT NOT NULL DEFAULT 'column_settings', auto_command_state TEXT DEFAULT NULL, auto_command_text TEXT DEFAULT NULL, auto_command_error TEXT DEFAULT NULL, auto_command_at TEXT DEFAULT NULL, worktree_skip_reason TEXT DEFAULT NULL, pr_merge_readiness TEXT DEFAULT NULL, workflow_id TEXT DEFAULT NULL, workflow_project_id TEXT DEFAULT NULL, route_start_swimlane_id TEXT DEFAULT NULL, route_last_swimlane_id TEXT DEFAULT NULL, skipped_swimlane_ids TEXT DEFAULT NULL, wait_swimlane_ids TEXT DEFAULT NULL, canvas_x REAL DEFAULT NULL, canvas_y REAL DEFAULT NULL, plan_approval TEXT DEFAULT NULL, artifacts TEXT NOT NULL DEFAULT '[]', dismissed_artifacts TEXT NOT NULL DEFAULT '[]', pr_head_sha TEXT DEFAULT NULL, pr_head_branch TEXT DEFAULT NULL, pr_head_repository TEXT DEFAULT NULL, pr_maintainer_can_push INTEGER DEFAULT NULL, pr_head_local_sha TEXT DEFAULT NULL, local_artifacts TEXT NOT NULL DEFAULT '[]', design_agent_conversation TEXT DEFAULT NULL, external_repository TEXT DEFAULT NULL, automations_disabled INTEGER NOT NULL DEFAULT 0, fork_point_sha TEXT DEFAULT NULL);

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
      agent_session_id TEXT,
      command TEXT NOT NULL,
      cwd TEXT NOT NULL,
      permission_mode TEXT,
      prompt TEXT,
      status TEXT NOT NULL DEFAULT 'running',
      exit_code INTEGER,
      started_at TEXT NOT NULL,
      suspended_at TEXT,
      exited_at TEXT
    , suspended_by TEXT DEFAULT NULL, total_cost_usd REAL DEFAULT NULL, total_input_tokens INTEGER DEFAULT NULL, total_output_tokens INTEGER DEFAULT NULL, model_id TEXT DEFAULT NULL, model_display_name TEXT DEFAULT NULL, total_duration_ms INTEGER DEFAULT NULL, tool_call_count INTEGER DEFAULT NULL, lines_added INTEGER DEFAULT NULL, lines_removed INTEGER DEFAULT NULL, files_changed INTEGER DEFAULT NULL, tool_breakdown TEXT DEFAULT NULL, compaction_count INTEGER NOT NULL DEFAULT 0, used_percentage REAL DEFAULT NULL, isolated_swimlane_id TEXT DEFAULT NULL, applied_model TEXT DEFAULT NULL, applied_effort TEXT DEFAULT NULL, last_pty_cols INTEGER DEFAULT NULL, last_pty_rows INTEGER DEFAULT NULL, result_tokens_read_at TEXT DEFAULT NULL, launch_failed_at TEXT DEFAULT NULL, start_blocked_reason TEXT DEFAULT NULL, account_id TEXT DEFAULT NULL, transcript_path TEXT DEFAULT NULL, cli_target TEXT DEFAULT NULL, start_head_sha TEXT DEFAULT NULL, open_turn TEXT DEFAULT NULL, carried_owner_turn TEXT DEFAULT NULL, agent_never_ran_at TEXT DEFAULT NULL, prompt_owed_swimlane_id TEXT DEFAULT NULL, owed_messages TEXT DEFAULT NULL, queued_at TEXT DEFAULT NULL, conversation_missing_at TEXT DEFAULT NULL);

CREATE TABLE usage_history (
      id TEXT PRIMARY KEY,
      session_record_id TEXT NOT NULL UNIQUE,
      recorded_at TEXT NOT NULL,
      session_started_at TEXT NOT NULL,
      session_type TEXT,
      total_cost_usd REAL NOT NULL,
      total_input_tokens INTEGER NOT NULL DEFAULT 0,
      total_output_tokens INTEGER NOT NULL DEFAULT 0,
      total_duration_ms INTEGER,
      tool_call_count INTEGER NOT NULL DEFAULT 0,
      model_id TEXT,
      model_display_name TEXT,
      lines_added INTEGER NOT NULL DEFAULT 0,
      lines_removed INTEGER NOT NULL DEFAULT 0,
      files_changed INTEGER NOT NULL DEFAULT 0,
      compaction_count INTEGER NOT NULL DEFAULT 0,
      agent TEXT,
      effort TEXT
    , conversation_id TEXT, cumulative_cost_usd REAL, cumulative_duration_ms INTEGER);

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

CREATE TABLE backlog_tasks (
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
      , assignee TEXT DEFAULT NULL, due_date TEXT DEFAULT NULL, item_type TEXT DEFAULT NULL, external_metadata TEXT DEFAULT NULL, external_repository TEXT DEFAULT NULL);

CREATE INDEX idx_backlog_position ON backlog_tasks(position);

CREATE INDEX idx_backlog_external ON backlog_tasks(external_source, external_id);

CREATE TABLE backlog_attachments (
        id TEXT PRIMARY KEY,
        backlog_task_id TEXT NOT NULL REFERENCES backlog_tasks(id) ON DELETE CASCADE,
        filename TEXT NOT NULL,
        file_path TEXT NOT NULL,
        media_type TEXT NOT NULL,
        size_bytes INTEGER NOT NULL,
        created_at TEXT NOT NULL
      );

CREATE INDEX idx_backlog_attachments_task_id ON backlog_attachments(backlog_task_id);

CREATE UNIQUE INDEX idx_tasks_display_id ON tasks(display_id);

CREATE TABLE project_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);

CREATE TABLE session_transcripts (
      session_id TEXT PRIMARY KEY,
      transcript TEXT NOT NULL DEFAULT '',
      size_bytes INTEGER NOT NULL DEFAULT 0,
      created_at TEXT NOT NULL,
      updated_at TEXT NOT NULL
    );

CREATE TABLE session_transcript_chunks (
      session_id TEXT NOT NULL,
      seq INTEGER NOT NULL,
      chars INTEGER NOT NULL,
      bytes INTEGER NOT NULL,
      created_at TEXT NOT NULL,
      text TEXT NOT NULL,
      PRIMARY KEY (session_id, seq)
    );

CREATE TABLE handoffs (
      id TEXT PRIMARY KEY,
      task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
      from_session_id TEXT REFERENCES sessions(id) ON DELETE SET NULL,
      to_session_id TEXT REFERENCES sessions(id) ON DELETE SET NULL,
      from_agent TEXT NOT NULL,
      to_agent TEXT NOT NULL,
      trigger TEXT NOT NULL,
      created_at TEXT NOT NULL
    , session_history_path TEXT);

CREATE INDEX idx_handoffs_task_id ON handoffs(task_id);

CREATE TABLE memory_chunks (
      id INTEGER PRIMARY KEY,
      corpus TEXT NOT NULL DEFAULT 'conversation',
      doc_id TEXT NOT NULL,
      seq INTEGER NOT NULL,
      session_id TEXT,
      task_id TEXT,
      agent_session_id TEXT,
      role TEXT NOT NULL,
      text TEXT NOT NULL,
      content_hash TEXT NOT NULL,
      token_estimate INTEGER NOT NULL,
      ts_start INTEGER,
      ts_end INTEGER,
      turn_uuid_start TEXT,
      turn_uuid_end TEXT,
      embedded_model TEXT,
      meta_json TEXT,
      created_at TEXT NOT NULL,
      UNIQUE(corpus, doc_id, seq)
    );

CREATE INDEX idx_memory_chunks_session ON memory_chunks(session_id);

CREATE INDEX idx_memory_chunks_embedded ON memory_chunks(embedded_model);

CREATE VIRTUAL TABLE memory_chunks_fts USING fts5(
      text,
      content='memory_chunks',
      content_rowid='id',
      tokenize='unicode61 remove_diacritics 2'
    );

CREATE TRIGGER trg_memory_chunks_fts_ai AFTER INSERT ON memory_chunks
    WHEN new.corpus <> 'code' BEGIN
      INSERT INTO memory_chunks_fts(rowid, text) VALUES (new.id, new.text);
    END;

CREATE TRIGGER trg_memory_chunks_fts_ad AFTER DELETE ON memory_chunks
    WHEN old.corpus <> 'code' BEGIN
      INSERT INTO memory_chunks_fts(memory_chunks_fts, rowid, text) VALUES ('delete', old.id, old.text);
    END;

CREATE TRIGGER trg_memory_chunks_fts_au AFTER UPDATE OF text ON memory_chunks
    WHEN old.corpus <> 'code' BEGIN
      INSERT INTO memory_chunks_fts(memory_chunks_fts, rowid, text) VALUES ('delete', old.id, old.text);
      INSERT INTO memory_chunks_fts(rowid, text) VALUES (new.id, new.text);
    END;

CREATE TABLE memory_index_state (
      corpus TEXT NOT NULL,
      doc_id TEXT NOT NULL,
      session_id TEXT,
      source_path TEXT,
      source_mtime_ms INTEGER,
      source_size INTEGER,
      entry_count INTEGER NOT NULL DEFAULT 0,
      chunk_count INTEGER NOT NULL DEFAULT 0,
      status TEXT NOT NULL DEFAULT 'ok',
      indexed_at TEXT NOT NULL,
      resume_point TEXT,
      PRIMARY KEY (corpus, doc_id)
    );

CREATE TABLE memory_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);

CREATE TABLE memory_doc_sums (
      corpus TEXT NOT NULL,
      doc_id TEXT NOT NULL,
      version INTEGER NOT NULL DEFAULT 0,
      model_tag TEXT NOT NULL,
      dimensions INTEGER NOT NULL,
      chunk_count INTEGER NOT NULL,
      embedded_count INTEGER NOT NULL,
      indexed_at TEXT,
      text_bytes INTEGER NOT NULL,
      folded_count INTEGER NOT NULL,
      full_sum BLOB,
      prefix_through_seq INTEGER NOT NULL DEFAULT -1,
      prefix_count INTEGER NOT NULL DEFAULT 0,
      prefix_text_bytes INTEGER NOT NULL DEFAULT 0,
      prefix_sum BLOB,
      PRIMARY KEY (corpus, doc_id)
    );

CREATE TRIGGER trg_memory_chunks_doc_sums_ad AFTER DELETE ON memory_chunks BEGIN
      UPDATE memory_doc_sums
         SET full_sum = NULL,
             prefix_through_seq = CASE WHEN prefix_through_seq >= old.seq THEN -1 ELSE prefix_through_seq END,
             prefix_count = CASE WHEN prefix_through_seq >= old.seq THEN 0 ELSE prefix_count END,
             prefix_text_bytes = CASE WHEN prefix_through_seq >= old.seq THEN 0 ELSE prefix_text_bytes END,
             prefix_sum = CASE WHEN prefix_through_seq >= old.seq THEN NULL ELSE prefix_sum END,
             version = version + 1
       WHERE corpus = old.corpus AND doc_id = old.doc_id
         AND (full_sum IS NOT NULL OR prefix_through_seq >= old.seq);
    END;

CREATE TRIGGER trg_memory_chunks_doc_sums_au AFTER UPDATE OF embedded_model ON memory_chunks
    WHEN old.embedded_model IS NOT NULL AND (new.embedded_model IS NULL OR new.embedded_model <> old.embedded_model) BEGIN
      UPDATE memory_doc_sums
         SET full_sum = NULL,
             prefix_through_seq = CASE WHEN prefix_through_seq >= old.seq THEN -1 ELSE prefix_through_seq END,
             prefix_count = CASE WHEN prefix_through_seq >= old.seq THEN 0 ELSE prefix_count END,
             prefix_text_bytes = CASE WHEN prefix_through_seq >= old.seq THEN 0 ELSE prefix_text_bytes END,
             prefix_sum = CASE WHEN prefix_through_seq >= old.seq THEN NULL ELSE prefix_sum END,
             version = version + 1
       WHERE corpus = old.corpus AND doc_id = old.doc_id
         AND (full_sum IS NOT NULL OR prefix_through_seq >= old.seq);
    END;

CREATE TABLE memory_task_summaries (
      task_id TEXT PRIMARY KEY,
      summary TEXT NOT NULL,
      input_hash TEXT NOT NULL,
      agent TEXT NOT NULL,
      model TEXT,
      effort TEXT,
      created_at TEXT NOT NULL
    );

CREATE TABLE conversation_turn_usage (
      turn_uuid TEXT PRIMARY KEY,
      agent_session_id TEXT,
      session_id TEXT,
      task_id TEXT,
      model TEXT,
      ts INTEGER,
      input_tokens INTEGER NOT NULL DEFAULT 0,
      output_tokens INTEGER NOT NULL DEFAULT 0,
      cache_creation_input_tokens INTEGER NOT NULL DEFAULT 0,
      cache_read_input_tokens INTEGER NOT NULL DEFAULT 0,
      recorded_at TEXT NOT NULL
    , subagent_id TEXT DEFAULT NULL, agent_type TEXT DEFAULT NULL, spawn_depth INTEGER DEFAULT NULL, parent_tool_use_id TEXT DEFAULT NULL);

CREATE INDEX idx_turn_usage_task ON conversation_turn_usage(task_id);

CREATE INDEX idx_turn_usage_session ON conversation_turn_usage(session_id);

CREATE INDEX idx_turn_usage_ts ON conversation_turn_usage(ts);

CREATE INDEX idx_turn_usage_agent_type ON conversation_turn_usage(agent_type, ts);

CREATE INDEX idx_turn_usage_main_session ON conversation_turn_usage(session_id, ts, input_tokens, output_tokens) WHERE subagent_id IS NULL;

CREATE TABLE turn_spawn_links (
      tool_use_id TEXT PRIMARY KEY,
      turn_uuid TEXT NOT NULL,
      recorded_at TEXT NOT NULL
    );

CREATE INDEX idx_turn_spawn_links_turn ON turn_spawn_links(turn_uuid);

CREATE TABLE session_activity_intervals (
      id INTEGER PRIMARY KEY AUTOINCREMENT,
      session_id TEXT NOT NULL,
      task_id TEXT,
      disposition TEXT NOT NULL,
      state TEXT NOT NULL,
      previous_state TEXT NOT NULL,
      enter_trigger TEXT NOT NULL,
      started_ms INTEGER NOT NULL,
      started_at TEXT NOT NULL,
      ended_ms INTEGER,
      ended_at TEXT,
      duration_ms INTEGER,
      exit_trigger TEXT,
      recorded_at TEXT NOT NULL
    , reason_kind TEXT DEFAULT NULL, agent TEXT NOT NULL DEFAULT 'task');

CREATE INDEX idx_activity_intervals_task ON session_activity_intervals(task_id);

CREATE INDEX idx_activity_intervals_session ON session_activity_intervals(session_id);

CREATE INDEX idx_activity_intervals_started ON session_activity_intervals(started_ms);

CREATE INDEX idx_activity_intervals_open ON session_activity_intervals(session_id, ended_ms);

CREATE INDEX idx_sessions_task_started ON sessions(task_id, started_at DESC);

CREATE INDEX idx_sessions_task_type_isolation_started ON sessions(task_id, session_type, isolated_swimlane_id, started_at DESC);

CREATE INDEX idx_sessions_status ON sessions(status);

CREATE INDEX idx_sessions_agent_session_id ON sessions(agent_session_id);

CREATE INDEX idx_tasks_session_id ON tasks(session_id);

CREATE INDEX idx_tasks_external ON tasks(external_source, external_id);

CREATE INDEX idx_usage_history_session_started_at ON usage_history(session_started_at);

CREATE INDEX idx_usage_history_recorded_at ON usage_history(recorded_at);

CREATE INDEX idx_usage_history_conversation ON usage_history(conversation_id, session_started_at);

CREATE TABLE remote_item_cache (
      external_source   TEXT NOT NULL,
      repository        TEXT NOT NULL,
      external_id       TEXT NOT NULL,
      remote_updated_at TEXT NOT NULL,
      state_category    TEXT NOT NULL,
      payload           TEXT NOT NULL,
      fetched_at        TEXT NOT NULL,
      PRIMARY KEY (external_source, repository, external_id)
    );

CREATE TABLE boards (
        id TEXT PRIMARY KEY,
        name TEXT,
        position INTEGER NOT NULL,
        is_home INTEGER NOT NULL DEFAULT 0,
        needs_write INTEGER NOT NULL DEFAULT 0,
        unwritten_team_columns TEXT,
        created_at TEXT NOT NULL
      );

CREATE UNIQUE INDEX idx_boards_home ON boards(is_home) WHERE is_home = 1;

CREATE TABLE schema_meta (
      key TEXT PRIMARY KEY,
      value TEXT NOT NULL
    );

CREATE TABLE column_automations (
      id TEXT PRIMARY KEY,
      swimlane_id TEXT NOT NULL REFERENCES swimlanes(id) ON DELETE CASCADE,
      name TEXT NOT NULL,
      type TEXT NOT NULL,
      trigger TEXT NOT NULL DEFAULT 'enter',
      position INTEGER NOT NULL,
      enabled INTEGER NOT NULL DEFAULT 1,
      config_json TEXT NOT NULL,
      created_at TEXT NOT NULL,
      updated_at TEXT NOT NULL
    , condition TEXT DEFAULT NULL, max_runs INTEGER DEFAULT NULL, final_line TEXT DEFAULT NULL, text_match_source TEXT DEFAULT NULL, filter_json TEXT DEFAULT NULL);

CREATE INDEX idx_column_automations_lookup ON column_automations(swimlane_id, trigger, position);

CREATE TABLE automation_runs (
      id TEXT PRIMARY KEY,
      automation_id TEXT NOT NULL,
      automation_name TEXT NOT NULL,
      type TEXT NOT NULL,
      task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
      swimlane_id TEXT NOT NULL,
      trigger TEXT NOT NULL,
      status TEXT NOT NULL,
      detail TEXT,
      attempts INTEGER NOT NULL DEFAULT 0,
      started_at TEXT NOT NULL,
      finished_at TEXT
    , condition_met INTEGER DEFAULT NULL, condition_reason TEXT DEFAULT NULL, background_call_id TEXT DEFAULT NULL, final_line_met INTEGER DEFAULT NULL, final_line_reason TEXT DEFAULT NULL);

CREATE INDEX idx_automation_runs_task ON automation_runs(task_id, started_at DESC);

CREATE INDEX idx_automation_runs_automation ON automation_runs(automation_id, started_at DESC);

CREATE UNIQUE INDEX idx_column_automations_name ON column_automations(swimlane_id, name COLLATE NOCASE);

CREATE TABLE task_moves (
      id TEXT PRIMARY KEY,
      task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
      from_swimlane_id TEXT,
      to_swimlane_id TEXT NOT NULL,
      origin TEXT NOT NULL,
      reason TEXT,
      at TEXT NOT NULL
    , owner_requested INTEGER NOT NULL DEFAULT 0);

CREATE INDEX idx_task_moves_task ON task_moves(task_id, at DESC);

CREATE INDEX idx_task_moves_to_column ON task_moves(to_swimlane_id, at DESC);

CREATE TABLE workflows (
      id TEXT PRIMARY KEY,
      title TEXT NOT NULL,
      brief TEXT,
      source_task_id TEXT,
      state TEXT NOT NULL DEFAULT 'draft',
      draft_json TEXT,
      color_slot INTEGER NOT NULL DEFAULT 1,
      revision INTEGER NOT NULL DEFAULT 1,
      created_at TEXT NOT NULL,
      started_at TEXT,
      finished_at TEXT
    , agent_name TEXT DEFAULT NULL, agent_session_id TEXT DEFAULT NULL, agent_cwd TEXT DEFAULT NULL, agent_cli_target TEXT DEFAULT NULL, agent_read_project_ids TEXT NOT NULL DEFAULT '[]', agent_pty_cols INTEGER DEFAULT NULL, agent_pty_rows INTEGER DEFAULT NULL, paused_at TEXT DEFAULT NULL, reopened_tasks TEXT DEFAULT NULL, plan_approval TEXT DEFAULT NULL);

CREATE INDEX idx_workflows_state ON workflows(state);

CREATE INDEX idx_tasks_workflow ON tasks(workflow_id);

CREATE TABLE task_links (
      id TEXT PRIMARY KEY,
      workflow_id TEXT NOT NULL REFERENCES workflows(id) ON DELETE CASCADE,
      blocker_project_id TEXT NOT NULL,
      blocker_task_id TEXT NOT NULL,
      blocked_project_id TEXT NOT NULL,
      blocked_task_id TEXT NOT NULL,
      created_at TEXT NOT NULL
    );

CREATE INDEX idx_task_links_workflow ON task_links(workflow_id);

CREATE INDEX idx_task_links_blocker ON task_links(blocker_task_id);

CREATE INDEX idx_task_links_blocked ON task_links(blocked_task_id);

CREATE UNIQUE INDEX idx_task_links_pair ON task_links(blocker_task_id, blocked_task_id);

CREATE TABLE remote_command_terminals (
      session_id TEXT NOT NULL PRIMARY KEY,
      host_id TEXT NOT NULL,
      task_tag TEXT NOT NULL,
      slot TEXT NOT NULL UNIQUE,
      cwd TEXT NOT NULL,
      host_cwd TEXT NOT NULL,
      agent_name TEXT NOT NULL,
      agent_session_id TEXT,
      branch TEXT,
      permission_mode TEXT,
      used INTEGER NOT NULL,
      cols INTEGER,
      rows INTEGER
    );

CREATE TABLE design_guide_deliveries (
      conversation_id TEXT PRIMARY KEY,
      guide_hash TEXT NOT NULL,
      sent_at TEXT NOT NULL
    );

CREATE TABLE design_agent_usage (
      session_id TEXT PRIMARY KEY,
      task_id TEXT NOT NULL,
      conversation_id TEXT,
      agent TEXT,
      model_id TEXT,
      model_display_name TEXT,
      effort TEXT,
      session_started_at TEXT NOT NULL,
      recorded_at TEXT NOT NULL,
      cumulative_cost_usd REAL NOT NULL,
      cumulative_duration_ms INTEGER,
      context_input_tokens INTEGER NOT NULL,
      context_output_tokens INTEGER NOT NULL,
      tool_call_count INTEGER NOT NULL,
      compaction_count INTEGER NOT NULL
    );

CREATE INDEX idx_design_agent_usage_task ON design_agent_usage(task_id, session_started_at);

CREATE TABLE background_calls (
      id TEXT PRIMARY KEY,
      job TEXT NOT NULL,
      task_id TEXT,
      swimlane_id TEXT,
      agent TEXT NOT NULL,
      requested_model TEXT,
      model TEXT,
      effort TEXT,
      input_tokens INTEGER,
      cache_creation_input_tokens INTEGER,
      cache_read_input_tokens INTEGER,
      output_tokens INTEGER,
      cost_usd REAL,
      duration_ms INTEGER NOT NULL,
      outcome TEXT NOT NULL,
      detail TEXT,
      started_at TEXT NOT NULL
    );

CREATE INDEX idx_background_calls_started ON background_calls(started_at);

CREATE INDEX idx_background_calls_task ON background_calls(task_id, started_at DESC);

CREATE INDEX idx_automation_runs_background_call ON automation_runs(background_call_id);

CREATE TABLE session_typed_messages (
      id TEXT PRIMARY KEY,
      session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
      text_hash TEXT NOT NULL,
      created_at TEXT NOT NULL
    );

CREATE INDEX idx_session_typed_messages_session ON session_typed_messages(session_id, created_at);

CREATE TABLE transcript_archive_state (
      agent_session_id TEXT PRIMARY KEY,
      session_id TEXT,
      source_path TEXT,
      resume_offset INTEGER NOT NULL DEFAULT 0,
      check_hash TEXT,
      carry TEXT,
      source_size INTEGER,
      source_mtime_ms REAL,
      revision INTEGER NOT NULL DEFAULT 0,
      updated_at TEXT NOT NULL
    );

CREATE TABLE transcript_archive_rows (
      agent_session_id TEXT NOT NULL,
      row_start INTEGER NOT NULL,
      piece INTEGER NOT NULL,
      piece_count INTEGER NOT NULL,
      source_end INTEGER NOT NULL,
      entry_count INTEGER NOT NULL,
      payload BLOB NOT NULL,
      PRIMARY KEY (agent_session_id, row_start, piece)
    );

CREATE TABLE command_terminal_history (
      agent_session_id TEXT PRIMARY KEY,
      agent_name TEXT NOT NULL,
      label TEXT,
      first_prompt TEXT,
      cwd TEXT NOT NULL,
      started_at TEXT NOT NULL,
      touched_at TEXT,
      ended_at TEXT,
      updated_at TEXT NOT NULL
    , cli_target TEXT DEFAULT NULL, named_by_user INTEGER NOT NULL DEFAULT 0, slot TEXT DEFAULT NULL, task_tag TEXT DEFAULT NULL, last_pty_cols INTEGER DEFAULT NULL, last_pty_rows INTEGER DEFAULT NULL, model TEXT DEFAULT NULL, effort TEXT DEFAULT NULL);

CREATE TABLE "session_messages_sent" (
          id TEXT PRIMARY KEY,
          session_id TEXT REFERENCES sessions(id) ON DELETE CASCADE,
          task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
          caller_session_id TEXT,
          caller_task_id TEXT,
          caller_project_id TEXT,
          message TEXT NOT NULL,
          status TEXT NOT NULL,
          error TEXT,
          created_at TEXT NOT NULL
        , template INTEGER NOT NULL DEFAULT 0, agent TEXT NOT NULL DEFAULT 'task');

CREATE INDEX idx_session_messages_sent_session_id ON session_messages_sent(session_id);

CREATE INDEX idx_session_messages_sent_task_status ON session_messages_sent(task_id, status);

CREATE TABLE task_issue_links (
        id TEXT PRIMARY KEY,
        task_id TEXT DEFAULT NULL,
        backlog_task_id TEXT DEFAULT NULL,
        tracker TEXT NOT NULL,
        issue_id TEXT NOT NULL,
        display_id TEXT NOT NULL,
        repository TEXT DEFAULT NULL,
        url TEXT NOT NULL,
        title TEXT DEFAULT NULL,
        position INTEGER NOT NULL DEFAULT 0,
        created_at TEXT NOT NULL
      );

CREATE UNIQUE INDEX idx_task_issue_links_task ON task_issue_links(task_id, url) WHERE task_id IS NOT NULL;

CREATE UNIQUE INDEX idx_task_issue_links_backlog ON task_issue_links(backlog_task_id, url) WHERE backlog_task_id IS NOT NULL;

CREATE INDEX idx_task_issue_links_issue ON task_issue_links(tracker, issue_id);

CREATE INDEX idx_tasks_archived ON tasks(archived_at, id, labels) WHERE archived_at IS NOT NULL;

CREATE INDEX idx_tasks_archived_by_column ON tasks(swimlane_id, archived_at, id) WHERE archived_at IS NOT NULL;
