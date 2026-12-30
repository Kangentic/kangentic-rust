(() => {
  const now = new Date().toISOString();
  const tip = 'a1b2c3d4e5f60718293a4b5c6d7e8f9012345678';
  const parent = 'b2c3d4e5f60718293a4b5c6d7e8f9012345678a1';

  window.__mockGitDiff = {
    files: [
      {
        path: 'src/working-one.ts', status: 'M', insertions: 2, deletions: 1, original: 'a', modified: 'b',
        language: 'typescript',
      },
      {
        path: 'src/working-two.ts', status: 'A', insertions: 5, deletions: 0, original: '', modified: 'c',
        language: 'typescript',
      },
    ],
    totalInsertions: 7,
    totalDeletions: 1,
  };
  window.__mockGitDiffByCommit = {
    [tip]: {
      files: [
        {
          path: 'src/committed.ts', status: 'M', insertions: 3, deletions: 1, original: 'old', modified: 'new',
          language: 'typescript',
        },
      ],
      totalInsertions: 3,
      totalDeletions: 1,
    },
  };
  window.__mockCommitGraph = {
    commits: [
      {
        hash: tip, shortHash: 'a1b2c3d', parents: [parent], authorName: 'Ada', authorTimestamp: now,
        subject: 'wire the selection bar',
      },
      {
        hash: parent, shortHash: 'b2c3d4e', parents: [], authorName: 'Ada', authorTimestamp: now,
        subject: 'start the branch',
      },
    ],
    tipHash: tip,
    baseHash: parent,
    mergeBaseHash: parent,
    currentBranch: 'feature/selection-bar',
    truncated: false,
  };

  window.__mockPreConfigure((state) => {
    state.projects.push({
      id: 'proj-selection-bar', name: 'Selection Bar Test', path: '/mock/selection-bar-test', github_url: null,
      default_agent: 'claude', last_opened: now, created_at: now,
    });
    state.DEFAULT_SWIMLANES.forEach((lane, position) => {
      state.swimlanes.push({ ...lane, id: `lane-${position}`, position, created_at: now });
    });
    state.sessions.push({
      id: 'sess-selection-bar', taskId: 'task-selection-bar', projectId: 'proj-selection-bar', pid: 9980,
      status: 'running', shell: 'bash', cwd: '/mock/selection-bar-test', startedAt: now, exitCode: null,
    });
    state.tasks.push({
      id: 'task-selection-bar', title: 'Selection Bar Task', description: '',
      swimlane_id: state.swimlanes.find((lane) => lane.name === 'Code Review').id, position: 0, agent: 'claude',
      session_id: 'sess-selection-bar', worktree_path: '/mock/worktrees/selection-bar',
      branch_name: 'feature/selection-bar', pr_number: null, pr_url: null, base_branch: 'main', archived_at: null,
      created_at: now, updated_at: now,
    });
    return { currentProjectId: 'proj-selection-bar' };
  });
})();
