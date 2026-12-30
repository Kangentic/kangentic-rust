window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.projects.push({
    id: 'proj-embed-picker', name: 'Embed Picker', path: '/mock/embed-picker', github_url: null, default_agent: 'claude',
    position: 0, last_opened: now, created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach((template, position) => {
    state.swimlanes.push({ ...template, id: state.uuid(), position, created_at: now });
  });
  // What the core says of the local model and of the index.
  return { currentProjectId: 'proj-embed-picker', memoryStatus: ${STATUS} };
});
