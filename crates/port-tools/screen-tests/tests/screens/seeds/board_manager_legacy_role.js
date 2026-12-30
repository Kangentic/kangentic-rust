// All seven columns, because the mock adds none of its own once there is one. An icon of its own wins over the role, so the two
// columns that a case opens have none.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.projects.push({
    id: 'proj-legacy-role', name: 'Legacy Role Test', path: '/mock/projects/legacy-role', github_url: null,
    default_agent: 'claude', last_opened: now, created_at: now,
  });
  const changes = { Planning: { role: 'planning', icon: null }, 'To Do': { icon: null } };
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    const id = 'lane-lr-' + lane.name.toLowerCase().replace(/\s+/g, '-');
    state.swimlanes.push({ ...lane, id, position, created_at: now, ...changes[lane.name] });
  });
  return { currentProjectId: 'proj-legacy-role' };
});
