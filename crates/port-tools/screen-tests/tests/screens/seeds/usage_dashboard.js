window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  const project = (id, name, path) => ({
    id, name, path, github_url: null, default_agent: 'claude', last_opened: now, created_at: now,
  });
  state.projects.push(
    project('proj-usage-a', 'Usage Alpha', '/mock/usage-a'),
    project('proj-usage-b', 'Usage Beta', '/mock/usage-b'),
  );
  state.DEFAULT_SWIMLANES.forEach((lane, index) => {
    state.swimlanes.push({
      id: `lane-usage-${index}`, name: lane.name, role: lane.role, color: lane.color, icon: lane.icon,
      is_archived: lane.is_archived, permission_strategy: lane.permission_strategy || null,
      auto_spawn: lane.auto_spawn || false, position: index, created_at: now,
    });
  });
  return { currentProjectId: 'proj-usage-a' };
});
