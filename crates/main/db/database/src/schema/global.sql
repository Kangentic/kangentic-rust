CREATE TABLE projects (
      id TEXT PRIMARY KEY,
      name TEXT NOT NULL,
      path TEXT NOT NULL,
      github_url TEXT,
      default_agent TEXT NOT NULL DEFAULT 'claude',
      last_opened TEXT NOT NULL,
      created_at TEXT NOT NULL
    , group_id TEXT DEFAULT NULL, position INTEGER NOT NULL DEFAULT 0, default_model TEXT DEFAULT NULL, default_effort TEXT DEFAULT NULL, remote_host_id TEXT DEFAULT NULL, remote_path TEXT DEFAULT NULL);

CREATE TABLE global_config (
      key TEXT PRIMARY KEY,
      value TEXT NOT NULL
    );

CREATE TABLE project_groups (
        id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        position INTEGER NOT NULL,
        is_collapsed INTEGER NOT NULL DEFAULT 0
      );

CREATE TABLE dev_ports (
      port INTEGER PRIMARY KEY,
      project_id TEXT NOT NULL,
      task_id TEXT NOT NULL,
      allocated_at TEXT NOT NULL
    );

CREATE INDEX idx_dev_ports_project ON dev_ports(project_id);

CREATE INDEX idx_dev_ports_task ON dev_ports(task_id);

CREATE TABLE ssh_hosts (
      id TEXT PRIMARY KEY,
      name TEXT NOT NULL,
      destination TEXT NOT NULL,
      key_path TEXT DEFAULT NULL,
      key_created INTEGER NOT NULL DEFAULT 0,
      created_at TEXT NOT NULL
    , removed_at TEXT DEFAULT NULL, reveal_pending INTEGER NOT NULL DEFAULT 0);

CREATE TABLE agent_accounts (
      id TEXT PRIMARY KEY,
      agent TEXT NOT NULL,
      kind TEXT NOT NULL CHECK (kind IN ('default', 'folder', 'key-file')),
      folder_path TEXT,
      key_file_path TEXT,
      key_names TEXT NOT NULL DEFAULT '[]',
      email TEXT,
      plan TEXT,
      status TEXT NOT NULL DEFAULT 'ok',
      position INTEGER NOT NULL,
      history_private INTEGER NOT NULL DEFAULT 0,
      last_usage_json TEXT,
      last_usage_at TEXT,
      created_at TEXT NOT NULL
    , org_id TEXT DEFAULT NULL, absent_windows_json TEXT DEFAULT NULL, refused_at TEXT DEFAULT NULL, refused_text TEXT DEFAULT NULL, picked_at TEXT DEFAULT NULL, hidden_at TEXT DEFAULT NULL, usage_source TEXT DEFAULT NULL);

CREATE INDEX idx_agent_accounts_agent ON agent_accounts(agent, position);

CREATE TABLE removed_agent_accounts (
      id TEXT PRIMARY KEY,
      agent TEXT NOT NULL,
      name TEXT NOT NULL,
      removed_at TEXT NOT NULL
    );
