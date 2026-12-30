// One open project, with or without the status bar.
window.__mockPreConfigure(function (state) {
  var ts = new Date().toISOString();
  state.projects.push({
    id: 'drawer-proj', name: 'Drawer Project', path: '/mock/drawer-project', github_url: null,
    default_agent: 'claude', group_id: null, position: 0, last_opened: ts, created_at: ts,
  });
  state.DEFAULT_SWIMLANES.forEach(function (lane, index) {
    state.swimlanes.push(Object.assign({}, lane, { id: 'drawer-lane-' + index, position: index, created_at: ts }));
  });
  state.config.statusBarVisible = ${HAS_STATUS_BAR};
  return { currentProjectId: 'drawer-proj' };
});
