// Two projects with the usual columns, and the changes of a test for some of them.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  const changes = ${LANES};
  [['proj-icons-a', 'Icons A'], ['proj-icons-b', 'Icons B']].forEach(([id, name]) => {
    state.projects.push({ id, name, path: '/mock/projects/' + id, github_url: null, default_agent: 'claude', last_opened: now, created_at: now });
    state.DEFAULT_SWIMLANES.forEach((lane, position) => {
      const own = changes.filter((change) => change.project === id && change.lane === lane.name).map((change) => change.patch);
      state.swimlanes.push(Object.assign({}, lane, { id: id + '-lane-' + position, position, created_at: now, projectId: id }, ...own));
    });
  });
  return { currentProjectId: 'proj-icons-a' };
});
