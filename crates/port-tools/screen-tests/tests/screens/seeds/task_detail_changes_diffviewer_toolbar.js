window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.projects.push({
    id: 'proj-diffviewer-toolbar', name: 'DiffViewer Toolbar Test', path: '/mock/diffviewer-toolbar-test',
    github_url: null, default_agent: 'claude', last_opened: now, created_at: now,
  });
  const idOf = (lane) => `lane-tv-${lane.toLowerCase().replace(/\s+/g, '-')}`;
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({ ...lane, id: idOf(lane.name), position, created_at: now });
  });
  // With a running session the window shows the task's terminal and the Changes button, and no form.
  state.sessions.push({
    id: 'sess-diffviewer-toolbar', taskId: 'task-diffviewer-toolbar', projectId: 'proj-diffviewer-toolbar',
    pid: 8888, status: 'running', shell: 'bash', cwd: '/mock/diffviewer-toolbar-test', startedAt: now, exitCode: null,
  });
  state.tasks.push({
    id: 'task-diffviewer-toolbar', display_id: 1, title: 'DiffViewer Toolbar Task',
    description: 'Task used to exercise the DiffViewer toolbar',
    swimlane_id: idOf('Code Review'), position: 0, agent: 'claude', session_id: 'sess-diffviewer-toolbar',
    worktree_path: '/mock/worktrees/diffviewer-toolbar', branch_name: 'feature/diffviewer-toolbar',
    pr_number: null, pr_url: null, base_branch: 'main', archived_at: null, created_at: now, updated_at: now,
  });
  return { currentProjectId: 'proj-diffviewer-toolbar' };
});
