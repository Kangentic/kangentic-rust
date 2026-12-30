// A second project with nothing in it, to go to and come back from.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.projects.push({
    id: 'project-other', name: 'Other project', path: '/mock/other-project', github_url: null, default_agent: 'claude',
    last_opened: now, created_at: now,
  });
});
