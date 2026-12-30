// Two projects: two running sessions in the first, one in the second.
(() => {
  const snapshotOf = ${SNAPSHOT_OF};
  // The panel's questions are answered from `__stats`. While `__holdStats` is set, each one waits until `__answerStats`.
  window.__heldStats = 0;
  window.__stats = Object.fromEntries(['one-session', 'two-session', 'other-session'].map((id) => [id, snapshotOf(id)]));
  window.electronAPI.sessions.getActivityStats = (sessionId) => {
    const answer = window.__stats[sessionId] || null;
    if (!window.__holdStats) return Promise.resolve(answer);
    window.__heldStats += 1;
    return new Promise((resolve) => {
      const before = window.__answerStats;
      window.__answerStats = () => {
        if (before) before();
        resolve(answer);
      };
    });
  };
  window.__mockPreConfigure((state) => {
    const now = new Date().toISOString();
    const first = 'proj-overlay-first';
    const second = 'proj-overlay-second';
    state.config.developer = { ...state.config.developer, activityDebugOverlay: ${IS_ON} };
    [[first, 'Overlay First'], [second, 'Overlay Second']].forEach(([id, name]) => {
      state.projects.push({
        id, name, path: '/mock/' + id, github_url: null, default_agent: 'claude', last_opened: now, created_at: now,
      });
    });
    if (${IS_ON_IN_PROJECT}) state.projectConfigs['/mock/' + first] = { developer: { activityDebugOverlay: true } };
    state.DEFAULT_SWIMLANES.forEach((lane, position) => {
      state.swimlanes.push({ ...lane, id: 'lane-' + position, position, created_at: now });
    });
    [['one', 'Task one', first], ['two', 'Task two', first], ['other', 'Task other', second]].forEach(([name, title, project], index) => {
      state.sessions.push({
        id: name + '-session', taskId: 'task-' + name, projectId: project, pid: 100 + index, status: 'running', shell: 'bash',
        cwd: '/mock/' + project, startedAt: now, exitCode: null, resuming: false,
      });
      state.tasks.push({
        id: 'task-' + name, display_id: index + 1, title, description: '', swimlane_id: 'lane-2', position: index, agent: 'claude',
        session_id: name + '-session', worktree_path: null, branch_name: null, pr_number: null, pr_url: null, base_branch: null,
        labels: [], priority: 0, attachment_count: 0, archived_at: null, created_at: now, updated_at: now,
      });
    });
    return { currentProjectId: first };
  });
})();
