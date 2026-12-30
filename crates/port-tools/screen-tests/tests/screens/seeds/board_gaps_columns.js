window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  ['Alpha', 'Beta'].forEach((name) => {
    state.projects.push({
      id: 'proj-' + name.toLowerCase(), name, path: '/mock/' + name.toLowerCase(), github_url: null,
      default_agent: 'claude', last_opened: now, created_at: now,
    });
  });
  const lanes = state.DEFAULT_SWIMLANES.slice();
  for (let extra = 0; extra < ${EXTRA_COLUMNS}; extra += 1) {
    lanes.splice(lanes.length - 1, 0, { ...lanes[1], name: 'Extra ' + extra, role: null });
  }
  lanes.forEach((lane, position) => {
    state.swimlanes.push({
      ...lane, id: 'lane-' + lane.name.replace(/ /g, '-'), position, created_at: now,
      color: lane.name === 'Testing' ? '#123456' : lane.color,
    });
  });
  Object.assign(state.config, ${CONFIG});
  return { currentProjectId: 'proj-alpha' };
});
// The mock never says that the personal board file was applied, so the page keeps who listens.
window.__localApplied = [];
window.electronAPI.boardConfig.onLocalApplied = (callback) => {
  window.__localApplied.push(callback);
  return () => {};
};
