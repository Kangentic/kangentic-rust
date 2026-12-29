window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  const project = (id, name, group, position) => ({
    id, name, path: `/mock/${id}`, github_url: null, default_agent: 'claude',
    group_id: group, position, last_opened: now, created_at: now,
  });
  state.projectGroups.push({ id: 'search-group-1', name: 'MyGroup', position: 0, is_collapsed: true });
  state.projects.push(
    project('search-proj-in', 'InGroup', 'search-group-1', 0),
    project('search-proj-out', 'Ungrouped', null, 1),
  );
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({ ...lane, id: `search-lane-${position}`, position, created_at: now });
  });
  return { currentProjectId: 'search-proj-in' };
});
