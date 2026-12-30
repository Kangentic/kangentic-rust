window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.projects.push({
    id: '${PROJECT}', name: 'Popout Loading', path: '/mock/popout-loading', github_url: null, default_agent: 'claude', group_id: null,
    position: 0, last_opened: now, created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach((template, position) => {
    state.swimlanes.push({ ...template, id: `lane-popout-${position}`, position, created_at: now });
  });
  // A group of settings keeps those that the test does not name.
  for (const [name, value] of Object.entries(${CONFIG})) {
    state.config[name] = typeof value === 'object' ? { ...state.config[name], ...value } : value;
  }
  return { currentProjectId: '${PROJECT}' };
});
