(() => {
  const now = new Date().toISOString();
  const summary = ${SUMMARY};
  window.__mockBranchSummary = { ...summary, lastCommit: { ...summary.lastCommit, timestamp: now } };
  window.__mockGitDiff = ${DIFF};
  window.__mockPreConfigure((state) => {
    const path = '/mock/branch-header-test';
    state.projects.push({
      id: 'proj-branch-header', name: 'Branch Header Test', path, github_url: null, default_agent: 'claude',
      last_opened: now, created_at: now,
    });
    const laneIds = {};
    state.DEFAULT_SWIMLANES.forEach((lane, position) => {
      const id = 'lane-' + lane.name.toLowerCase().replace(/\s+/g, '-');
      laneIds[lane.name] = id;
      state.swimlanes.push({ ...lane, id, position, created_at: now });
    });
    state.sessions.push({
      id: 'sess-branch-header', taskId: 'task-branch-header', projectId: 'proj-branch-header', pid: 9999,
      status: 'running', shell: 'bash', cwd: path, startedAt: now, exitCode: null,
    });
    state.tasks.push({
      id: 'task-branch-header', title: 'Branch Header Task', description: '', swimlane_id: laneIds['Code Review'],
      position: 0, agent: 'claude', session_id: 'sess-branch-header', worktree_path: '/mock/worktrees/branch-header',
      pr_number: null, pr_url: null, base_branch: 'main', archived_at: null, created_at: now, updated_at: now,
      ...${TASK},
    });
    return { currentProjectId: 'proj-branch-header' };
  });
})();
