window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  const path = '/mock/offscreen-test';
  state.projects.push({
    id: 'proj-offscreen', name: 'Offscreen Surface Test', path, github_url: null, default_agent: 'claude',
    last_opened: now, created_at: now,
  });
  state.projectConfigs[path] = { browser: { enabled: true } };
  const laneIds = {};
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    const id = `lane-off-${lane.name.toLowerCase().replace(/\s+/g, '-')}`;
    laneIds[lane.name] = id;
    state.swimlanes.push({ ...lane, id, position, created_at: now });
  });
  state.sessions.push({
    id: 'sess-offscreen', taskId: 'task-offscreen', projectId: 'proj-offscreen', pid: 9981, status: 'running',
    shell: 'bash', cwd: path, startedAt: now, exitCode: null,
  });
  const task = {
    description: 'Drives the offscreen-surface indicators', swimlane_id: laneIds['Code Review'], agent: 'claude',
    worktree_path: null, branch_name: null, pr_number: null, pr_url: null, base_branch: 'main', archived_at: null,
    created_at: now, updated_at: now,
  };
  state.tasks.push({ ...task, id: 'task-offscreen', title: 'Offscreen Surface Task', position: 0, session_id: 'sess-offscreen' });
  state.tasks.push({ ...task, id: 'task-offscreen-other', title: 'Unrelated Task', position: 1, session_id: null });
  return { currentProjectId: 'proj-offscreen' };
});
