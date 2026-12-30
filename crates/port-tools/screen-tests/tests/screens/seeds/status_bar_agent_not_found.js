// One open project, whose agent is Codex.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.projects.push({
    id: 'proj-status-bar-agent', name: 'Codex Project', path: '/mock/status-bar-agent', github_url: null,
    default_agent: 'codex', last_opened: now, created_at: now,
  });
  return { currentProjectId: 'proj-status-bar-agent' };
});
