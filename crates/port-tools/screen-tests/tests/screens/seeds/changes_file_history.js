(() => {
  const now = new Date().toISOString();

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
  window.__mockFileHistory = {
    commits: [
      { hash: 'newer-commit', shortHash: 'newerco', authorName: 'Ada', authorTimestamp: now, subject: 'refine index' },
      { hash: 'older-commit', shortHash: 'olderco', authorName: 'Bea', authorTimestamp: now, subject: 'introduce index' },
    ],
  };
  window.__mockGitDiffByCommit = {
    'older-commit': {
      files: [
        {
          path: 'src/index.ts', status: 'A', insertions: 10, deletions: 0, original: '', modified: 'introduced',
          language: 'typescript',
        },
      ],
      totalInsertions: 10,
      totalDeletions: 0,
    },
  };

  window.__mockPreConfigure((state) => {
    state.projects.push({
      id: 'proj-file-history', name: 'File History Test', path: '/mock/file-history-test', github_url: null,
      default_agent: 'claude', last_opened: now, created_at: now,
    });
    state.DEFAULT_SWIMLANES.forEach((lane, position) => {
      state.swimlanes.push({ ...lane, id: `lane-${position}`, position, created_at: now });
    });
    state.sessions.push({
      id: 'sess-file-history', taskId: 'task-file-history', projectId: 'proj-file-history', pid: 9999,
      status: 'running', shell: 'bash', cwd: '/mock/file-history-test', startedAt: now, exitCode: null,
    });
    state.tasks.push({
      id: 'task-file-history', title: 'File History Task',
      description: 'Task used for the per-file history popover test',
      swimlane_id: state.swimlanes.find((lane) => lane.name === 'Code Review').id, position: 0, agent: 'claude',
      session_id: 'sess-file-history', worktree_path: '/mock/worktrees/file-history',
      branch_name: 'feature/file-history', pr_number: null, pr_url: null, base_branch: 'main', archived_at: null,
      created_at: now, updated_at: now,
    });
    return { currentProjectId: 'proj-file-history' };
  });
})();
