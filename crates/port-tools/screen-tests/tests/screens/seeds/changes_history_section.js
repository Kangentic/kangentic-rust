(() => {
  const now = new Date().toISOString();
  const commit = (letter, parents, subject) => ({
    hash: `hs-${letter.repeat(3)}`, shortHash: `hs${letter.repeat(5)}`, parents, authorName: 'Ada',
    authorTimestamp: now, subject,
  });

  window.__mockCommitGraph = {
    commits: [
      commit('a', ['hs-bbb'], 'third commit'),
      commit('b', ['hs-ccc'], 'second commit'),
      commit('c', [], 'first commit'),
    ],
    tipHash: 'hs-aaa',
    baseHash: 'hs-ccc',
    mergeBaseHash: 'hs-ccc',
    currentBranch: 'feature/history-section',
    truncated: false,
  };
  window.__mockGitDiff = {
    files: [
      {
        path: 'docs/database.md', status: 'M', insertions: 2, deletions: 1, original: 'a', modified: 'b',
        language: 'markdown',
      },
    ],
    totalInsertions: 2,
    totalDeletions: 1,
  };

  window.__mockPreConfigure((state) => {
    state.projects.push({
      id: 'proj-history-section', name: 'History Section Test', path: '/mock/history-section-test', github_url: null,
      default_agent: 'claude', last_opened: now, created_at: now,
    });
    state.DEFAULT_SWIMLANES.forEach((lane, position) => {
      state.swimlanes.push({ ...lane, id: `lane-${position}`, position, created_at: now });
    });
    const addTask = (name, title, position, pid, more) => {
      state.sessions.push({
        id: `sess-${name}`, taskId: `task-${name}`, projectId: 'proj-history-section', pid, status: 'running',
        shell: 'bash', cwd: '/mock/history-section-test', startedAt: now, exitCode: null,
      });
      state.tasks.push({
        id: `task-${name}`, title, description: '',
        swimlane_id: state.swimlanes.find((lane) => lane.name === 'Code Review').id, position, agent: 'claude',
        session_id: `sess-${name}`, worktree_path: `/mock/worktrees/${name}`, branch_name: `feature/${name}`,
        pr_number: null, pr_url: null, base_branch: 'main', archived_at: null, created_at: now, updated_at: now, ...more,
      });
    };
    addTask('history-section', 'History Section Task', 0, 9990, {});
    // What an older version kept for a task: the changes are open, and History is closed for this task alone.
    addTask('history-restored', 'History Restored Task', 1, 9991, {
      detail_view_state: JSON.stringify({ changesOpen: true, changesHistoryCollapsed: true }),
    });
    return { currentProjectId: 'proj-history-section' };
  });
})();
