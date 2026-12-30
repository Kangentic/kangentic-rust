// Two projects that differ in each default and each setting, so that a value of the wrong one shows.
window.__mockPreConfigure(function (state) {
  var ts = new Date().toISOString();
  [
    ['proj-settings-target-a', 'Target Alpha', '/mock/target-alpha', 'opus', 'high', 'plan', false],
    ['proj-settings-target-b', 'Target Beta', '/mock/target-beta', 'sonnet', 'low', 'auto', true],
  ].forEach(function (row, index) {
    state.projects.push({
      id: row[0], name: row[1], path: row[2], github_url: null, default_agent: 'claude', default_model: row[3],
      default_effort: row[4], group_id: null, position: index, last_opened: ts, created_at: ts,
    });
    // Neither mode is the default of Kimi, so a change to that agent writes one. The first refresh is not the app's default, so it
    // shows whether the settings of the project were read.
    state.projectConfigs[row[2]] = {
      agent: { permissionMode: row[5] },
      git: { prAutoRefresh: row[6], prBypassCountsAsReady: true },
    };
    state.config.onboardedProjectIds = (state.config.onboardedProjectIds || []).concat(row[0]);
  });
  state.DEFAULT_SWIMLANES.forEach(function (lane, index) {
    state.swimlanes.push(Object.assign({}, lane, { id: 'lane-settings-target-' + index, position: index, created_at: ts }));
  });
  return { currentProjectId: ${BOARD} };
});
