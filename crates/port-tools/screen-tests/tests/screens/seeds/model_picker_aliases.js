window.__mockAgentListOverrides = ${AGENTS};
window.__mockPreConfigure(function (state) {
  var projectId = 'proj-model-aliases';
  var taskId = '${TASK_ID}';
  var sessionId = '${SESSION_ID}';
  var laneId = '${LANE_ID}';
  var defaultModel = ${DEFAULT_MODEL};
  var timestamp = new Date().toISOString();
  var project = {
    id: projectId, name: 'Model Aliases Context Bar', path: '/mock/model-aliases',
    github_url: null, default_agent: 'claude', last_opened: timestamp, created_at: timestamp,
  };
  if (defaultModel) project.default_model = defaultModel;
  state.projects.push(project);
  state.DEFAULT_SWIMLANES.forEach(function (swimlane, index) {
    state.swimlanes.push({
      id: index === 0 ? laneId : state.uuid(), name: swimlane.name, role: swimlane.role, color: swimlane.color, icon: swimlane.icon,
      is_archived: swimlane.is_archived, permission_strategy: swimlane.permission_strategy ?? null,
      auto_spawn: swimlane.auto_spawn ?? false, position: index, created_at: timestamp,
    });
  });
  state.sessions.push({
    id: sessionId, taskId: taskId, projectId: projectId, pid: 9999, status: 'running',
    shell: 'bash', cwd: '/mock/model-aliases', startedAt: timestamp, exitCode: null, resuming: false,
  });
  state.tasks.push({
    id: taskId, title: 'Alias Popover Task', description: '', swimlane_id: laneId, position: 0,
    agent: 'claude', session_id: sessionId, worktree_path: null, branch_name: null, pr_number: null,
    pr_url: null, base_branch: null, labels: [], priority: 0, model_override: null, effort_override: null,
    attachment_count: 0, archived_at: null, created_at: timestamp, updated_at: timestamp,
  });
  return { currentProjectId: projectId };
});
