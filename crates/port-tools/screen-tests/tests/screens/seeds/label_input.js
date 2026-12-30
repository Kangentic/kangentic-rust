window.__mockPreConfigure(function (state) {
  var now = new Date().toISOString();
  var path = '/mock/label-input-clip';
  state.projects.push({
    id: 'proj-label-input-clip', name: 'Label Input Clip Test', path: path, github_url: null, default_agent: 'claude',
    last_opened: now, created_at: now,
  });
  // The field knows these labels as soon as the form is there.
  state.projectConfigs[path] = {
    backlog: { labelColors: { research: '#3b82f6', 'agent-adapter': '#8b5cf6', 'agent-context': '#06b6d4' } },
  };
  state.DEFAULT_SWIMLANES.forEach(function (lane, index) {
    var id = 'lane-clip-' + lane.name.toLowerCase().replace(/\s+/g, '-');
    state.swimlanes.push(Object.assign({}, lane, { id: id, position: index, created_at: now }));
  });
  state.tasks.push({
    id: 'task-label-input-clip', title: 'Label Dropdown Clip Task', description: 'Its form has the field with the list.',
    swimlane_id: 'lane-clip-to-do', position: 0, agent: 'claude', session_id: null, worktree_path: null, branch_name: null,
    pr_number: null, pr_url: null, pr_state: null, base_branch: null, use_worktree: 0, labels: [], priority: 0,
    attachment_count: 0, archived_at: null, created_at: now, updated_at: now,
  });
  return { currentProjectId: 'proj-label-input-clip' };
});
