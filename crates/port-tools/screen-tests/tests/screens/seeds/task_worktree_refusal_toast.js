// Beside the paused task that has no work tree: one in To Do, and a paused one that has its work tree already.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  const laneOf = (name) => state.swimlanes.find((lane) => lane.name === name).id;
  const task = {
    description: '', agent: 'claude', session_id: null, worktree_path: null, branch_name: null, pr_number: null, pr_url: null,
    base_branch: null,
    // It is held to the project folder, so choosing a work tree is a real change.
    use_worktree: 0, labels: [], run_mode: 'column_settings', archived_at: null, created_at: now, updated_at: now,
  };
  state.tasks.push(
    { ...task, id: 'task-todo', title: 'Task to do', swimlane_id: laneOf('To Do'), position: 0 },
    {
      ...task, id: 'task-has-worktree', title: 'Task with its tree', swimlane_id: laneOf('Executing'), position: 1,
      worktree_path: '/mock/sample-app/.kangentic/worktrees/has-worktree',
    },
  );
  state.sessions.push({
    id: 'session-has-worktree', taskId: 'task-has-worktree', projectId: 'project-one', pid: 9200, status: 'suspended', shell: 'bash',
    cwd: '/mock/sample-app', startedAt: now, exitCode: null,
  });
});
