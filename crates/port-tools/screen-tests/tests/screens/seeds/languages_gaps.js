window.__mockShippedLocales = ['en', 'de'];
window.__mockPreConfigure(function (state) {
  var project = 'proj-language-gap';
  var ts = new Date().toISOString();
  state.config.displayLanguage = 'de';
  state.projects.push({
    id: project, name: '${NAME}', path: '/mock/language-gap', github_url: null, default_agent: 'claude', last_opened: ts, created_at: ts,
  });
  state.DEFAULT_SWIMLANES.forEach(function (swimlane, index) {
    state.swimlanes.push(Object.assign({}, swimlane, { id: 'lane-language-' + index, position: index, created_at: ts }));
  });
  // Priority 4 has a name of the app, and 5 the one that is added below.
  [['task-default', 'Default priority', 4], ['task-typed', 'Typed priority', 5]].forEach(function (row, index) {
    state.tasks.push({
      id: row[0], title: row[1], description: '', swimlane_id: 'lane-language-0', position: index, labels: [], priority: row[2],
      display_id: index + 1, agent: null, session_id: null, worktree_path: null, branch_name: null, pr_number: null, pr_url: null,
      base_branch: null, archived_at: null, created_at: ts, updated_at: ts,
    });
  });
  state.config.backlog = Object.assign({}, state.config.backlog, {
    priorities: state.config.backlog.priorities.concat([{ label: 'Cancel', color: '#22c55e' }]),
  });
  return { currentProjectId: project };
});
