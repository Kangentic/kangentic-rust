window.__mockPreConfigure(function (state) {
  var now = new Date().toISOString();
  ['Alpha', 'Beta'].forEach(function (name, index) {
    state.projects.push({
      id: ['onf-proj-a', 'onf-proj-b'][index], name: 'Project ' + name, path: '/mock/onf-project-' + name.toLowerCase(),
      github_url: null, default_agent: 'claude', group_id: null, position: index, last_opened: now, created_at: now,
    });
  });
  state.DEFAULT_SWIMLANES.forEach(function (lane, index) {
    state.swimlanes.push(Object.assign({}, lane, { id: 'onf-lane-' + index, position: index, created_at: now }));
  });
  return { currentProjectId: 'onf-proj-a' };
});

// From then on the core knows only the first project, while the page still lists both.
window.__forgetSecondProject = function () {
  var now = new Date().toISOString();
  window.electronAPI.projects.list = async function () {
    return [{
      id: 'onf-proj-a', name: 'Project Alpha', path: '/mock/onf-project-alpha', github_url: null, default_agent: 'claude',
      default_model: null, default_effort: null, group_id: null, position: 0, last_opened: now, created_at: now,
    }];
  };
};
