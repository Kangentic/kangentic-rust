// A running workflow with three tasks in To Do. Planning gets an agent and a plan approval, and the tasks can have an agent of their own.
window.__mockWorkflows = [
  { workflow: { id: 'wf-plan-approval', title: 'Plan approval', state: 'running', draft: null, color_slot: 5 } },
];
window.__mockWorkflowLinks = [];
window.__mockPreConfigure(function (state) {
  var planning = ${PLANNING};
  var project = 'plan-approval-proj';
  var ts = new Date().toISOString();
  state.config.sidebar = { width: 240 };
  state.config.sidebarVisible = true;
  // Without an agent for workflows the app is not set up, and the workflow would not start.
  state.config.workflows = { agent: 'claude', model: 'haiku', effort: null };
  state.projects.push({
    id: project, name: 'kangentic', path: '/mock/kangentic', github_url: null, default_agent: 'claude',
    group_id: null, position: 0, last_opened: ts, created_at: ts,
  });
  state.DEFAULT_SWIMLANES.forEach(function (lane, index) {
    var own = lane.name === 'Planning' ? { agent_override: planning.agent, plan_approval: planning.approval } : {};
    state.swimlanes.push(Object.assign({}, lane, { id: 'lane-' + index, position: index, created_at: ts }, own));
  });
  [[501, 'First task'], [502, 'Second task'], [503, 'Third task']].forEach(function (row, index) {
    state.tasks.push({
      id: 't' + row[0], display_id: row[0], title: row[1], description: 'Planned by the workflow agent.',
      swimlane_id: 'lane-0', position: index, agent: 'claude', agent_override: planning.agentOfTasks || null,
      session_id: null, worktree_path: null, branch_name: null, pr_number: null, pr_url: null, pr_state: null,
      base_branch: null, use_worktree: 0, labels: [], priority: 0, plan_approval: null, attachment_count: 0,
      archived_at: null, workflow_id: 'wf-plan-approval', workflow_project_id: project,
      route_start_swimlane_id: null, route_last_swimlane_id: null, skipped_swimlane_ids: [],
      canvas_x: null, canvas_y: null, created_at: ts, updated_at: ts,
    });
  });
  return { currentProjectId: project };
});
