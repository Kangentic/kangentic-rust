// A second task with a running agent, beside the one of `one_agent.js`.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  const executing = state.swimlanes.find((lane) => lane.name === 'Executing');
  state.sessions.push({
    id: 'session-two', taskId: 'task-two', projectId: 'project-one', pid: 7302, status: 'running', shell: 'bash',
    cwd: '/mock/sample-app', startedAt: now, exitCode: null, resuming: false,
  });
  state.tasks.push({
    id: 'task-two', display_id: 2, title: 'Panel Task', description: '', swimlane_id: executing.id, position: 1, agent: 'claude',
    session_id: 'session-two', worktree_path: null, branch_name: null, pr_number: null, pr_url: null, base_branch: null,
    archived_at: null, created_at: now, updated_at: now,
  });
  state.activityCache['session-two'] = 'thinking';
});
