// One project that is open, with its columns and nothing in them. No terminal runs yet.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.projects.push({
    id: 'project-panel', name: 'Panel Project', path: '/mock/panel-project', github_url: null, default_agent: 'claude',
    last_opened: now, created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({ ...lane, id: `lane-panel-${position}`, position, created_at: now });
  });
  return { currentProjectId: 'project-panel' };
});
