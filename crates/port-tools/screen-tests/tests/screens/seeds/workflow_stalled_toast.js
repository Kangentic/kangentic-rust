window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  [
    { id: 'proj-workflow-stalled', name: 'Workflow Stalled Test', path: '/mock/workflow-stalled-test' },
    { id: 'proj-workflow-stalled-other', name: 'Background Project', path: '/mock/workflow-stalled-other' },
  ].forEach((project) => {
    state.projects.push({ ...project, github_url: null, default_agent: 'claude', last_opened: now, created_at: now });
  });
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({ ...lane, id: `lane-workflow-stalled-${position}`, position, created_at: now });
  });
  state.tasks.push({
    id: 'task-workflow-stalled', title: 'Refuse to spawn past the hard cap', description: 'The task a stalled workflow names.',
    swimlane_id: state.swimlanes.find((lane) => lane.name === 'Planning').id, position: 0, agent: 'claude', session_id: null,
    worktree_path: null, branch_name: null, pr_number: null, pr_url: null, base_branch: null, use_worktree: 0, labels: [],
    priority: 0, attachment_count: 0, archived_at: null, created_at: now, updated_at: now,
  });
  return { currentProjectId: 'proj-workflow-stalled' };
});
