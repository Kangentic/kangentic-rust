// A workflow with one planned task, and a third project with branches and a profile of its own.
window.__mockWorkflows = [{
  workflow: {
    id: 'wf-gap', title: 'Gap plan', state: 'draft', color_slot: 2, agent_name: 'claude',
    draft: {
      tasks: [{
        key: 'task-1', title: 'Token table', description: 'Planned.', project_id: null, existing_task_id: null,
        route_start_swimlane_id: null, route_last_swimlane_id: null, skipped_swimlane_ids: [], labels: [], priority: 0,
        canvas_x: null, canvas_y: null,
      }],
      links: [],
    },
  },
}];
window.__mockGitBranchesByProject = {
  'proj-gap-here': ['main', 'develop'],
  'proj-gap-phone': ['trunk', 'release/phone'],
};
window.__mockBoardProfilesByProject = {
  'proj-gap-phone': [{ id: 'profile-phone', name: 'Phone', columns: {} }],
};
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.config.workflows = { agent: 'claude', model: 'haiku', effort: null };
  state.projects.push({
    id: 'proj-gap-phone', name: 'Gap Phone', path: '/mock/gap-phone', github_url: null, default_agent: 'claude',
    group_id: null, position: 2, last_opened: now, created_at: now,
  });
  state.projectConfigs['/mock/gap-phone'] = { git: { defaultBaseBranch: 'trunk' } };
  return {};
});
