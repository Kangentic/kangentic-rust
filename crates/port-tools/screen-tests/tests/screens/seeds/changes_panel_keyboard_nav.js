window.__mockGitDiff = {
  files: ['a', 'b'].map((name) => ({
    path: `src/${name}.ts`, status: 'M', insertions: 1, deletions: 1,
    original: `old line ${name}`, modified: `new line ${name}`, language: 'typescript',
  })),
  totalInsertions: 2,
  totalDeletions: 2,
};
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.projects.push({
    id: 'proj-kbnav', name: 'KbNav Test', path: '/mock/kbnav-test', github_url: null,
    default_agent: 'claude', last_opened: now, created_at: now,
  });
  const idOf = (lane) => `lane-kb-${lane.toLowerCase().replace(/\s+/g, '-')}`;
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({ ...lane, id: idOf(lane.name), position, created_at: now });
  });
  state.sessions.push({
    id: 'sess-kbnav', taskId: 'task-kbnav', projectId: 'proj-kbnav', pid: 9999, status: 'running',
    shell: 'bash', cwd: '/mock/kbnav-test', startedAt: now, exitCode: null,
  });
  state.tasks.push({
    id: 'task-kbnav', title: 'KbNav Task',
    description: 'Task used for Changes panel keyboard navigation test',
    swimlane_id: idOf('Code Review'), position: 0, agent: 'claude', session_id: 'sess-kbnav',
    worktree_path: '/mock/worktrees/kbnav', branch_name: 'feature/kbnav',
    pr_number: null, pr_url: null, base_branch: 'main', archived_at: null, created_at: now, updated_at: now,
  });
  return { currentProjectId: 'proj-kbnav' };
});
