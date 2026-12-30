// The milliseconds that the core takes for what a session said before, by session.
window.__mockScrollbackDelayMs = ${DELAYS};
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  // The window of a task takes the middle 70 percent of the height. A low panel leaves the tabs below it in sight.
  state.config.terminal.panelHeight = 150;
  state.projects.push({
    id: 'project-arrival', name: 'Arrival Focus', path: '/mock/arrival-focus', github_url: null, default_agent: 'claude',
    last_opened: now, created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach((template, position) => {
    state.swimlanes.push({ ...template, id: `lane-${position}`, position, created_at: now });
  });
  const executing = state.swimlanes.find((lane) => lane.name === 'Executing').id;

  // The panel shows an agent that waits before one that works, so it begins with the first. Without that it takes the next in this order.
  [
    ['detail', 'Arrival Detail', 'idle'],
    ['fallback', 'Arrival Fallback', 'thinking'],
    ['other', 'Arrival Other', 'thinking'],
  ].forEach(([name, title, activity], position) => {
    state.sessions.push({
      id: `session-${name}`, taskId: `task-${name}`, projectId: 'project-arrival', pid: 7200 + position, status: 'running',
      shell: 'bash', cwd: '/mock/arrival-focus', startedAt: now, exitCode: null, resuming: false,
    });
    state.tasks.push({
      id: `task-${name}`, display_id: position + 1, title, description: '', swimlane_id: executing, position, agent: 'claude',
      session_id: `session-${name}`, worktree_path: null, branch_name: null, pr_number: null, pr_url: null, base_branch: null,
      archived_at: null, created_at: now, updated_at: now,
    });
    state.activityCache[`session-${name}`] = activity;
  });
  return { currentProjectId: 'project-arrival' };
});
