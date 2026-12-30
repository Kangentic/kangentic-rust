// Two more tasks: one with an agent, and one in To Do that never had one, so that its window opens on the form.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  const laneOf = (name) => state.swimlanes.find((lane) => lane.name === name).id;
  const usual = {
    description: '', position: 0, worktree_path: null, branch_name: null, pr_number: null, pr_url: null, base_branch: null,
    archived_at: null, created_at: now, updated_at: now,
  };
  state.sessions.push({
    id: 'session-beta', taskId: 'task-beta', projectId: 'project-one', pid: 1002, status: 'running', shell: 'bash',
    cwd: '/mock/sample-app', startedAt: now, exitCode: null,
  });
  state.tasks.push(
    {
      ...usual, id: 'task-beta', display_id: 2, title: 'Task Beta', swimlane_id: laneOf('Code Review'), agent: 'claude',
      session_id: 'session-beta',
    },
    {
      ...usual, id: 'task-gamma', display_id: 3, title: 'Task Gamma', swimlane_id: laneOf('To Do'), agent: null, session_id: null,
    },
  );
});
