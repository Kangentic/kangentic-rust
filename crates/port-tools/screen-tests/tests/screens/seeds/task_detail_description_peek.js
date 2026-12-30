// Another task beside the first, whose agent runs.
window.__mockPreConfigure((state) => {
  const first = state.tasks[0];
  state.tasks.push({ ...first, id: 'task-two', display_id: 2, title: 'Its neighbour', description: '', position: 1, session_id: 'session-two' });
  state.sessions.push({
    id: 'session-two', taskId: 'task-two', projectId: 'project-one', pid: 9998, status: 'running', shell: 'bash', cwd: '/mock/sample-app',
    startedAt: first.created_at, exitCode: null, resuming: false,
  });
});
