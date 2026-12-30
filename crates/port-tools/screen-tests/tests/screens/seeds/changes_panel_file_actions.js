window.__mockGitDiff = {
  files: [
    {
      path: 'src/index.ts', status: 'M', insertions: 4, deletions: 2, original: 'old', modified: 'new',
      language: 'typescript',
    },
  ],
  totalInsertions: 4,
  totalDeletions: 2,
};
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  const path = '/mock/file-actions-test';
  state.projects.push({
    id: 'proj-file-actions', name: 'File Actions Test', path, github_url: null, default_agent: 'claude',
    last_opened: now, created_at: now,
  });
  const laneIds = {};
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    const id = `lane-fa-${lane.name.toLowerCase().replace(/\s+/g, '-')}`;
    laneIds[lane.name] = id;
    state.swimlanes.push({ ...lane, id, position, created_at: now });
  });
  state.sessions.push({
    id: 'sess-file-actions', taskId: 'task-file-actions', projectId: 'proj-file-actions', pid: 9999,
    status: 'running', shell: 'bash', cwd: path, startedAt: now, exitCode: null,
  });
  state.tasks.push({
    id: 'task-file-actions', title: 'File Actions Task',
    description: 'Task used for Changes panel file context menu test', swimlane_id: laneIds['Code Review'], position: 0,
    agent: 'claude', session_id: 'sess-file-actions', worktree_path: '/mock/worktrees/file-actions',
    branch_name: 'feature/file-actions', pr_number: null, pr_url: null, base_branch: 'main', archived_at: null,
    created_at: now, updated_at: now,
  });
  return { currentProjectId: 'proj-file-actions' };
});
