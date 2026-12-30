// One project with a task that has no session, so opening it moves no terminal.
window.__mockPreConfigure(function (state) {
  var ts = new Date().toISOString();
  state.projects.push({
    id: 'divider-proj', name: 'Alpha', path: '/mock/alpha', github_url: null, default_agent: 'claude',
    group_id: null, position: 0, last_opened: ts, created_at: ts,
  });
  var todoLaneId = null;
  state.DEFAULT_SWIMLANES.forEach(function (lane, index) {
    if (lane.name === 'To Do') todoLaneId = 'divider-lane-' + index;
    state.swimlanes.push(Object.assign({}, lane, { id: 'divider-lane-' + index, position: index, created_at: ts }));
  });
  state.tasks.push({
    id: 'divider-task', display_id: 1, title: 'Divider Task', description: '', swimlane_id: todoLaneId, position: 0,
    agent: 'claude', session_id: null, worktree_path: null, branch_name: null, pr_number: null, pr_url: null,
    base_branch: null, archived_at: null, created_at: ts, updated_at: ts,
  });
  return { currentProjectId: 'divider-proj' };
});
