// Beside the paused task: one in To Do that never had an agent, and a second project with no task. `START` is the project that is open.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.projects.push({
    id: 'project-other', name: 'Somewhere else', path: '/mock/somewhere-else', github_url: null, default_agent: 'claude',
    last_opened: now, created_at: now,
  });
  state.tasks.push({
    id: 'task-todo', title: 'Not started yet', description: 'Seeded for the open',
    swimlane_id: state.swimlanes.find((lane) => lane.name === 'To Do').id, position: 0, agent: 'claude', session_id: null,
    worktree_path: null, branch_name: null, pr_number: null, pr_url: null, base_branch: null, use_worktree: 0, labels: [], priority: 0,
    attachment_count: 0, archived_at: null, created_at: now, updated_at: now, projectId: 'project-one',
  });
  return { currentProjectId: '${START}' };
});
