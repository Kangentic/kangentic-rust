window.__mockGitDiff = {
  files: [
    {
      path: 'src/index.ts', status: 'M', insertions: 1, deletions: 1, original: 'old', modified: 'new',
      language: 'typescript',
    },
  ],
  totalInsertions: 1,
  totalDeletions: 1,
};
// The label is drawn only beside a branch or a last commit.
window.__mockBranchSummary = {
  currentBranch: 'feature/base-label',
  ahead: 0,
  behind: 0,
  lastCommit: { hash: 'abc1234', subject: 'seed commit', timestamp: new Date().toISOString() },
};
// The second tag looks like a commit, and only a commit is shortened.
window.__mockGitRefs = {
  'v2.4.0': { kind: 'tag', sha: 'b'.repeat(40) },
  '202401011200ab': { kind: 'tag', sha: 'c'.repeat(40) },
};
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  const path = '/mock/base-label-test';
  state.projects.push({
    id: 'proj-base-label', name: 'Base Label Test', path, github_url: null, default_agent: 'claude',
    last_opened: now, created_at: now,
  });
  const laneIds = {};
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    const id = `lane-${lane.name.toLowerCase().replace(/\s+/g, '-')}`;
    laneIds[lane.name] = id;
    state.swimlanes.push({ ...lane, id, position, created_at: now });
  });
  [
    { key: 'default', title: 'Default Base Task', base: 'main', description: 'Cut from the project default base branch' },
    { key: 'custom', title: 'Custom Base Task', base: 'release/2.0', description: 'Cut from a custom (non-default) base branch' },
    { key: 'tag', title: 'Tag Base Task', base: 'v2.4.0', description: 'Cut from a release tag' },
    { key: 'hex-tag', title: 'Hex Tag Base Task', base: '202401011200ab', description: 'Cut from a date-stamped tag' },
  ].forEach(({ key, title, base, description }, position) => {
    state.sessions.push({
      id: `sess-base-label-${key}`, taskId: `task-base-label-${key}`, projectId: 'proj-base-label',
      pid: 9999 - position, status: 'running', shell: 'bash', cwd: path, startedAt: now, exitCode: null,
    });
    state.tasks.push({
      id: `task-base-label-${key}`, title, description, swimlane_id: laneIds['Code Review'], position, agent: 'claude',
      session_id: `sess-base-label-${key}`, worktree_path: `/mock/worktrees/base-label-${key}`,
      branch_name: `feature/base-label-${key}`, pr_number: null, pr_url: null, base_branch: base, archived_at: null,
      created_at: now, updated_at: now,
    });
  });
  return { currentProjectId: 'proj-base-label' };
});
