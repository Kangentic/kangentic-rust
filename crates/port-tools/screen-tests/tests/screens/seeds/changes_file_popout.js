(() => {
  const commit = 'c0ffee0000000000000000000000000000000001';
  window.__mockGitDiff = {
    files: [
      {
        path: 'docs/database.md', status: 'M', insertions: 3, deletions: 1,
        original: 'old doc', modified: 'new doc', language: 'markdown',
      },
      {
        path: 'src/index.ts', status: 'M', insertions: 4, deletions: 2,
        original: 'old', modified: 'new', language: 'typescript',
      },
    ],
    totalInsertions: 7,
    totalDeletions: 3,
  };
  window.__mockGitDiffByCommit = {
    [commit]: {
      files: [{
        path: 'docs/commit-file.md', status: 'M', insertions: 2, deletions: 2,
        original: 'was', modified: 'is', language: 'markdown',
      }],
    },
  };
  window.__mockCommitGraph = {
    commits: [{
      hash: commit, shortHash: 'c0ffee0', parents: [], authorName: 'Dev',
      authorTimestamp: '2026-01-01T00:00:00.000Z', subject: 'feat: commit-scoped fixture',
    }],
    tipHash: commit,
    baseHash: null,
    mergeBaseHash: null,
    currentBranch: 'feature/file-popout',
    truncated: false,
  };
  window.__mockPreConfigure((state) => {
    const now = new Date().toISOString();
    state.projects.push({
      id: 'proj-file-popout', name: 'File Popout Test', path: '/mock/file-popout-test', github_url: null,
      default_agent: 'claude', last_opened: now, created_at: now,
    });
    const laneOf = (name) => `lane-fp-${name.toLowerCase().replace(/\s+/g, '-')}`;
    state.DEFAULT_SWIMLANES.forEach((lane, position) => {
      state.swimlanes.push({ ...lane, id: laneOf(lane.name), position, created_at: now });
    });
    state.sessions.push({
      id: 'sess-file-popout', taskId: 'task-file-popout', projectId: 'proj-file-popout', pid: 9999, status: 'running',
      shell: 'bash', cwd: '/mock/file-popout-test', startedAt: now, exitCode: null,
    });
    state.tasks.push({
      id: 'task-file-popout', display_id: 77, title: 'File Popout Task',
      description: 'Task used for the per-file diff pop-out tests', swimlane_id: laneOf('Code Review'), position: 0,
      agent: 'claude', session_id: 'sess-file-popout', worktree_path: '/mock/worktrees/file-popout',
      branch_name: 'feature/file-popout', pr_number: null, pr_url: null, base_branch: 'main', archived_at: null,
      created_at: now, updated_at: now,
    });
    return { currentProjectId: 'proj-file-popout' };
  });
})();
