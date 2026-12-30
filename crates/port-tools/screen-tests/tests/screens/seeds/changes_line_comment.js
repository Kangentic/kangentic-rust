// Line 2 is another one, the old line 4 is gone, and line 5 ("six") is new.
window.__mockGitDiff = {
  files: [{
    path: 'src/picked.ts', status: 'M', insertions: 2, deletions: 2, language: 'typescript',
    original: 'one\ntwo\nthree\nfour\nfive\n', modified: 'one\nTWO\nthree\nfive\nsix\n',
  }],
};
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.projects.push({
    id: 'proj-line-comment', name: 'Line Comment Test', path: '/mock/line-comment-test', github_url: null,
    default_agent: 'claude', last_opened: now, created_at: now,
  });
  const laneOf = (name) => `lane-${name.toLowerCase().replace(/\s+/g, '-')}`;
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({ ...lane, id: laneOf(lane.name), position, created_at: now });
  });
  state.sessions.push({
    id: 'sess-line-comment', taskId: 'task-line-comment', projectId: 'proj-line-comment', pid: 9999, status: 'running',
    shell: 'bash', cwd: '/mock/line-comment-test', startedAt: now, exitCode: null,
  });
  state.tasks.push({
    id: 'task-line-comment', title: 'Line Comment Task', description: '', swimlane_id: laneOf('Code Review'), position: 0,
    agent: 'claude', session_id: 'sess-line-comment', worktree_path: '/mock/worktrees/line-comment',
    branch_name: 'feature/line-comment', pr_number: null, pr_url: null, base_branch: 'main', archived_at: null,
    created_at: now, updated_at: now,
  });
  return { currentProjectId: 'proj-line-comment' };
});
