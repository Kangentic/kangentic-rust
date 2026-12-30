// A second project beside the open one. The mock has one set of columns for all projects.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.projects.push({
    id: 'project-other', name: 'Other Project', path: '/mock/other-project', github_url: null, default_agent: 'claude',
    last_opened: now, created_at: now,
  });
});
