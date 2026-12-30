window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  const path = '/mock/browser-empty-test';
  state.projects.push({
    id: 'proj-browser-empty', name: 'Browser Empty State Test', path, github_url: null, default_agent: 'claude',
    last_opened: now, created_at: now,
  });
  const laneIds = {};
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    const id = `lane-${lane.name.toLowerCase().replace(/\s+/g, '-')}`;
    laneIds[lane.name] = id;
    state.swimlanes.push({ ...lane, id, position, created_at: now });
  });
  state.sessions.push({
    id: 'sess-browser-empty', taskId: 'task-browser-empty', projectId: 'proj-browser-empty', pid: 9999,
    status: 'running', shell: 'bash', cwd: path, startedAt: now, exitCode: null,
  });
  state.tasks.push({
    id: 'task-browser-empty', title: 'Empty Browser Task', description: 'Used to drive BrowserEmptyState',
    swimlane_id: laneIds['Code Review'], position: 0, agent: 'claude', session_id: 'sess-browser-empty',
    worktree_path: null, branch_name: null, pr_number: null, pr_url: null, base_branch: 'main', archived_at: null,
    created_at: now, updated_at: now,
  });
  return { currentProjectId: 'proj-browser-empty' };
});
