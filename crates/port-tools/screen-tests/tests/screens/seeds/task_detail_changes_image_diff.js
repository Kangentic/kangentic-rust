window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.projects.push({
    id: 'proj-image-diff', name: 'Image Diff Test', path: '/mock/image-diff-test',
    github_url: null, default_agent: 'claude', last_opened: now, created_at: now,
  });
  const idOf = (lane) => `lane-img-${lane.toLowerCase().replace(/\s+/g, '-')}`;
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({ ...lane, id: idOf(lane.name), position, created_at: now });
  });
  // With a running session the window shows the task's terminal and the Changes button, and no form.
  state.sessions.push({
    id: 'sess-image-diff', taskId: 'task-image-diff', projectId: 'proj-image-diff',
    pid: 8889, status: 'running', shell: 'bash', cwd: '/mock/image-diff-test', startedAt: now, exitCode: null,
  });
  state.tasks.push({
    id: 'task-image-diff', display_id: 1, title: 'Image Diff Task', description: 'Exercises the image view',
    swimlane_id: idOf('Code Review'), position: 0, agent: 'claude', session_id: 'sess-image-diff',
    worktree_path: '/mock/worktrees/image-diff', branch_name: 'feature/image-diff',
    pr_number: null, pr_url: null, base_branch: 'main', archived_at: null, created_at: now, updated_at: now,
  });
  return { currentProjectId: 'proj-image-diff' };
});
