(() => {
  // Each list gets files of its own, because the mock changes them as it stages.
  const file = (path, status, more = {}) => ({
    path, status, insertions: 2, deletions: 1, original: 'one\ntwo\n', modified: 'one\nthree\n', language: 'typescript',
    ...more,
  });
  const alsoStaged = ${ALSO_STAGED};
  const savedView = ${SAVED_VIEW};

  window.__mockGitDiffByScope = {
    working: { files: [file('src/routes.ts', 'M'), file('src/util.ts', 'M')] },
    staged: { files: [file('src/auth.ts', 'A'), ...alsoStaged.map((more) => file(more.path, more.status, more))] },
    branch: { files: [file('src/auth.ts', 'A'), file('src/routes.ts', 'M'), file('src/util.ts', 'M')] },
  };
  window.__mockGitWorkState = { uncommittedFileCount: 3, stagedFileCount: 1 };

  window.__mockPreConfigure((state) => {
    const now = new Date().toISOString();
    const projectId = 'proj-staging';
    const session = 'sess-staging';
    const worktree = '/mock/staging/.kangentic/worktrees/9';
    state.projects.push({
      id: projectId, name: 'Staging', path: '/mock/staging', github_url: null, default_agent: 'claude',
      default_model: null, default_effort: null, group_id: null, position: 0, last_opened: now, created_at: now,
    });
    state.DEFAULT_SWIMLANES.forEach((lane, position) => {
      state.swimlanes.push({ ...lane, id: 'lane-' + position, position, created_at: now });
    });
    const lane = state.swimlanes.find((candidate) => candidate.name === 'Executing') || state.swimlanes[2];
    state.tasks.push({
      id: 'task-staging', display_id: 9, title: 'Stage some files', description: 'Body', swimlane_id: lane.id,
      position: 0, agent: 'claude', session_id: session, worktree_path: worktree, branch_name: 'task-branch',
      base_branch: null, use_worktree: 1, pushed_branch: null, pr_number: null, pr_url: null, pr_state: null,
      pr_merge_readiness: null, labels: [], priority: 0, attachment_count: 0, archived_at: null, created_at: now,
      updated_at: now, detail_view_state: JSON.stringify({ changesOpen: true, ...savedView }),
    });
    state.sessions.push({
      id: session, taskId: 'task-staging', projectId, pid: 1, status: 'running', shell: 'bash', cwd: worktree,
      startedAt: now, exitCode: null, resuming: false,
    });
    // The agent is in the middle of its turn, and staging works all the same.
    state.activityCache[session] = 'thinking';
    return { currentProjectId: projectId };
  });
})();
