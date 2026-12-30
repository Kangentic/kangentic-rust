// The first project has an address, and a second one is there that has none.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.projectConfigs['/mock/browser-pane'].browser.defaultUrl = 'http://localhost:5173/';
  state.projects.push({
    id: 'proj-elsewhere', name: 'Pane Elsewhere', path: '/mock/elsewhere', github_url: null, default_agent: 'claude',
    last_opened: now, created_at: now,
  });
  // Without it the mock shows the task on both boards.
  state.tasks[0].projectId = 'proj-browser';
});
