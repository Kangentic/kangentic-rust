// A second task in Executing whose agent runs, beside the one of `one_agent.js`.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.sessions.push({
    id: 'session-two', taskId: 'task-two', projectId: 'project-one', pid: 9998, status: 'running', shell: 'bash',
    cwd: '/mock/sample-app', startedAt: now, exitCode: null, resuming: false,
  });
  state.activityCache['session-two'] = 'idle';
  state.tasks.push({
    id: 'task-two', title: 'Second Pane Task', description: 'The other half of the screen',
    swimlane_id: state.swimlanes.find((lane) => lane.name === 'Executing').id, position: 1, agent: 'claude',
    session_id: 'session-two', worktree_path: null, branch_name: null, pr_number: null, pr_url: null, base_branch: null,
    labels: [], priority: 0, archived_at: null, created_at: now, updated_at: now,
  });
  return { currentProjectId: 'project-one' };
});
