// A task in To Do beside the one with the agent. Its window opens on the form.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.tasks.push({
    id: 'task-todo', title: 'A planned task', description: 'Seeded task',
    swimlane_id: state.swimlanes.find((lane) => lane.name === 'To Do').id, position: 0, agent: null, session_id: null,
    worktree_path: null, branch_name: null, pr_number: null, pr_url: null, base_branch: null, labels: [], priority: 0, archived_at: null,
    created_at: now, updated_at: now,
  });
});
