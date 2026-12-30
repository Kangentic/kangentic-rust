// The session of the task that really runs, listed after the paused one.
window.__mockPreConfigure((state) => {
  state.sessions.push({
    id: 'session-live', taskId: 'task-one', projectId: 'project-one', pid: 60208, status: 'running', shell: 'bash',
    cwd: '/mock/sample-app', startedAt: new Date().toISOString(), exitCode: null, resuming: false,
  });
});
