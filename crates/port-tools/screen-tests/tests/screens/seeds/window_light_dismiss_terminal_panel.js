// A task in To Do that never had an agent. Its window takes no terminal, so the panel at the bottom keeps the one of the agent.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.tasks.push({
    id: 'task-without-session', display_id: 2, title: 'No Session Task', description: '',
    swimlane_id: state.swimlanes.find((lane) => lane.name === 'To Do').id, position: 0, agent: null, session_id: null,
    worktree_path: null, branch_name: null, pr_number: null, pr_url: null, base_branch: null, archived_at: null, created_at: now,
    updated_at: now,
  });
});
