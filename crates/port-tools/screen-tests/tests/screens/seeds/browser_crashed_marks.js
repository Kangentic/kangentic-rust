window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.projects.push({
    id: 'proj-crash-marks', name: 'Crash Marks', path: '/mock/crash-marks', github_url: null, default_agent: 'claude',
    last_opened: now, created_at: now,
  });
  state.projectConfigs['/mock/crash-marks'] = { browser: { enabled: true } };
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({ ...lane, id: `lane-cm-${position}`, position, created_at: now });
  });
  return { currentProjectId: 'proj-crash-marks' };
});
