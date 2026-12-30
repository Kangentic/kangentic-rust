window.__mockGitDiff = {
  files: [
    { path: 'src/a.ts', status: 'M', insertions: 3, deletions: 1, original: 'old a', modified: 'new a', language: 'typescript' },
    { path: 'src/b.ts', status: 'M', insertions: 2, deletions: 0, original: 'old b', modified: 'new b', language: 'typescript' },
  ],
};

window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.projects.push({
    id: 'proj-viewed', name: 'Viewed Test', path: '/mock/viewed-test', github_url: null,
    default_agent: 'claude', last_opened: now, created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({ ...lane, id: `lane-${position}`, position, created_at: now });
  });
  state.sessions.push({
    id: 'sess-viewed', taskId: 'task-viewed', projectId: 'proj-viewed', pid: 9999, status: 'running',
    shell: 'bash', cwd: '/mock/viewed-test', startedAt: now, exitCode: null,
  });
  state.tasks.push({
    id: 'task-viewed', title: 'Viewed Task', description: 'A task with two changed files',
    swimlane_id: state.swimlanes.find((lane) => lane.name === 'Code Review').id, position: 0,
    agent: 'claude', session_id: 'sess-viewed', worktree_path: '/mock/worktrees/viewed',
    branch_name: 'feature/viewed', pr_number: null, pr_url: null, base_branch: 'main',
    archived_at: null, created_at: now, updated_at: now,
  });
  return { currentProjectId: 'proj-viewed' };
});
