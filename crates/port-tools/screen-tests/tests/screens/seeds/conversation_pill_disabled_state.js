// Beside the task that never had an agent: one with an old session, one that is paused with nothing on record, one that runs and is not in
// the list of conversations yet, and one that is paused and in that list.
window.__mockPreConfigure((state) => {
  const add = (id, status) => {
    state.tasks.push({ ...state.tasks[0], id, display_id: state.tasks.length + 1, title: id, position: state.tasks.length });
    if (!status) return;
    const isRunning = status === 'running';
    state.sessions.push({
      id: `${id}-session`, taskId: id, projectId: 'project-one', pid: isRunning ? 4242 : null, status, shell: isRunning ? 'bash' : '',
      cwd: '/mock/sample-app', startedAt: new Date().toISOString(), exitCode: null, resuming: false,
    });
  };
  add('task-history');
  add('task-placeholder', 'suspended');
  add('task-running', 'running');
  add('task-paused', 'suspended');
  return {
    transcriptSessionsByTask: {
      'task-history': [window.__run('session-old')],
      'task-paused': [window.__run('task-paused-session', { exitedAt: null })],
    },
  };
});
