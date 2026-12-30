window.__mockGitDiff = { files: [] };

window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.projects.push({
    id: 'proj-refresh', name: 'Branch Summary Refresh Test', path: '/mock/branch-summary-refresh', github_url: null,
    default_agent: 'claude', last_opened: now, created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({ ...lane, id: `lane-${position}`, position, created_at: now });
  });
  state.sessions.push({
    id: 'sess-refresh', taskId: 'task-refresh', projectId: 'proj-refresh', pid: 9999, status: 'running',
    shell: 'bash', cwd: '/mock/branch-summary-refresh', startedAt: now, exitCode: null,
  });
  state.tasks.push({
    id: 'task-refresh', title: 'Branch Summary Refresh Task', description: 'A task with a branch',
    swimlane_id: state.swimlanes.find((lane) => lane.name === 'Code Review').id, position: 0,
    agent: 'claude', session_id: 'sess-refresh', worktree_path: '/mock/worktrees/branch-summary-refresh',
    branch_name: 'feature/branch-summary-refresh', pr_number: null, pr_url: null, base_branch: 'main',
    archived_at: null, created_at: now, updated_at: now,
  });
  return { currentProjectId: 'proj-refresh' };
});
