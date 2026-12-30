(() => {
  const now = new Date().toISOString();

  window.__mockGitDiff = {
    files: [
      {
        path: 'src/blamed.ts', status: 'M', insertions: 2, deletions: 1, original: 'line one\nline two\n',
        modified: 'line one\nline two changed\nline three\n', language: 'typescript',
      },
      {
        path: 'assets/deleted.ts', status: 'D', insertions: 0, deletions: 3, original: 'gone\n', modified: '',
        language: 'typescript',
      },
      // No picture, because the view of a picture has no View options.
      {
        path: 'assets/font.woff2', status: 'M', insertions: 0, deletions: 0, binary: true, original: '', modified: '',
        language: 'plaintext',
      },
      // Only the case that refreshes a file opens this one, and changes it.
      {
        path: 'src/refreshed.ts', status: 'M', insertions: 2, deletions: 1, original: 'alpha\nbeta',
        modified: 'alpha\nbeta changed\ngamma', language: 'typescript',
      },
      // Only the case of the late blame opens this one, and changes it.
      {
        path: 'src/switched.ts', status: 'M', insertions: 1, deletions: 1, original: 'uno\ndos',
        modified: 'uno\ndos changed', language: 'typescript',
      },
    ],
    totalInsertions: 2,
    totalDeletions: 4,
  };

  window.__mockBlame = {
    lines: [
      { line: 1, hash: 'a'.repeat(40), shortHash: 'aaaaaaa', author: 'Ada', date: now },
      { line: 2, hash: 'b'.repeat(40), shortHash: 'bbbbbbb', author: 'Bea', date: now },
      { line: 3, hash: 'a'.repeat(40), shortHash: 'aaaaaaa', author: 'Ada', date: now },
    ],
  };

  // An old commit that has a file of the working tree too.
  const commit = 'commit-blame-eligible';
  window.__mockGitDiffByCommit = {
    [commit]: {
      files: [
        {
          path: 'src/blamed.ts', status: 'M', insertions: 1, deletions: 0, original: 'line one\n',
          modified: 'line one\nline two\n', language: 'typescript',
        },
      ],
      totalInsertions: 1,
      totalDeletions: 0,
    },
  };
  window.__mockCommitGraph = {
    commits: [
      {
        hash: commit, shortHash: 'blame01', parents: [], authorName: 'Ada', authorTimestamp: now,
        subject: 'touch blamed.ts',
      },
    ],
    tipHash: commit,
    baseHash: commit,
    mergeBaseHash: commit,
    currentBranch: 'feature/blame-gutter',
    truncated: false,
  };

  window.__mockPreConfigure((state) => {
    state.projects.push({
      id: 'proj-blame-gutter', name: 'Blame Gutter Test', path: '/mock/blame-gutter-test', github_url: null,
      default_agent: 'claude', last_opened: now, created_at: now,
    });
    state.DEFAULT_SWIMLANES.forEach((lane, position) => {
      state.swimlanes.push({ ...lane, id: `lane-${position}`, position, created_at: now });
    });
    state.sessions.push({
      id: 'sess-blame-gutter', taskId: 'task-blame-gutter', projectId: 'proj-blame-gutter', pid: 9999,
      status: 'running', shell: 'bash', cwd: '/mock/blame-gutter-test', startedAt: now, exitCode: null,
    });
    state.tasks.push({
      id: 'task-blame-gutter', title: 'Blame Gutter Task', description: 'Task used for the DiffViewer blame gutter test',
      swimlane_id: state.swimlanes.find((lane) => lane.name === 'Code Review').id, position: 0, agent: 'claude',
      session_id: 'sess-blame-gutter', worktree_path: '/mock/worktrees/blame-gutter',
      branch_name: 'feature/blame-gutter', pr_number: null, pr_url: null, base_branch: 'main', archived_at: null,
      created_at: now, updated_at: now,
    });
    return { currentProjectId: 'proj-blame-gutter' };
  });
})();
