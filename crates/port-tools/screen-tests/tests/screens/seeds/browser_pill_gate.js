window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  const path = '/mock/browser-pill-test';
  state.projects.push({
    id: 'proj-browser-pill', name: 'Browser Pill Test', path, github_url: null, default_agent: 'claude',
    last_opened: now, created_at: now,
  });
  state.projectConfigs[path] = { browser: { enabled: ${ENABLED} } };
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({ ...lane, id: 'lane-' + position, position, created_at: now });
  });
  state.sessions.push({
    id: 'sess-browser-pill', taskId: 'task-browser-pill', projectId: 'proj-browser-pill', pid: 9999,
    status: 'running', shell: 'bash', cwd: path, startedAt: now, exitCode: null,
  });
  state.tasks.push({
    id: 'task-browser-pill', title: 'Pill Gate Task', description: 'Used to drive the Browser pill visibility gate',
    swimlane_id: state.swimlanes.find((lane) => lane.name === 'Code Review').id, position: 0, agent: 'claude',
    session_id: 'sess-browser-pill', worktree_path: '/mock/worktrees/pill-gate', branch_name: 'feature/pill-gate',
    pr_number: null, pr_url: null, base_branch: 'main', archived_at: null, created_at: now, updated_at: now,
  });
  return { currentProjectId: 'proj-browser-pill' };
});
