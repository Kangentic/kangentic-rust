window.__mockPreConfigure(function (state) {
  var now = new Date().toISOString();
  state.projects.push({
    id: 'proj-pr-url-test', name: 'PR URL Test', path: '/mock/pr-url-test', github_url: null, default_agent: 'claude',
    last_opened: now, created_at: now,
  });
  var laneIds = {};
  state.DEFAULT_SWIMLANES.forEach(function (lane, index) {
    laneIds[lane.name] = 'lane-pru-' + lane.name.toLowerCase().replace(/\s+/g, '-');
    state.swimlanes.push(Object.assign({}, lane, { id: laneIds[lane.name], position: index, created_at: now }));
  });
  state.swimlanes.find(function (lane) { return lane.name === 'Planning'; }).plan_exit_target_id = laneIds.Executing;

  // Each task lies in its column from the start, because a move into Planning would start an agent.
  [
    { id: 'todo', title: 'PR URL Todo Task', lane: 'To Do', position: 0, number: null },
    { id: 'planning-fill', title: 'PR URL Fill Task', lane: 'Planning', position: 0, number: null },
    { id: 'planning-clear', title: 'PR URL Clear Task', lane: 'Planning', position: 1, number: 99 },
    { id: 'planning-repoint', title: 'PR URL Repoint Task', lane: 'Planning', position: 2, number: 50 },
  ].forEach(function (task) {
    state.tasks.push({
      id: 'task-pr-url-' + task.id, title: task.title, description: '', swimlane_id: laneIds[task.lane],
      position: task.position, agent: 'claude', session_id: null, worktree_path: null, branch_name: null,
      pr_number: task.number, pr_url: task.number && 'https://github.com/owner/repo/pull/' + task.number,
      pr_state: task.number && 'merged', base_branch: null, use_worktree: 0, labels: [], priority: 0, attachment_count: 0,
      archived_at: null, created_at: now, updated_at: now,
    });
  });
  return { currentProjectId: 'proj-pr-url-test' };
});
