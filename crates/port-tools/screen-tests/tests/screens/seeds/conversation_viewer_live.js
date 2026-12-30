// A task whose first agent is paused while a second one runs. The window is opened for the paused one, and what the core says of that
// one alone would be no reason to ask again.
window.__mockPreConfigure((state) => {
  state.tasks.push({
    ...state.tasks[0], id: 'task-live', display_id: 2, title: 'Live session switch', position: 1, session_id: 'session-running',
  });
  state.sessions.push({
    id: 'session-running', taskId: 'task-live', projectId: 'project-one', pid: 9999, status: 'running', shell: 'bash',
    cwd: '/mock/sample-app', startedAt: new Date().toISOString(), exitCode: null, resuming: false,
  });
});

// The conversation of that task, with the first agent in this state.
window.__liveConversation = (sessionStatus, entries, other) => window.__conversation('session-paused', entries, {
  taskId: 'task-live', taskTitle: 'Live session switch', sessionStatus,
  sessions: [
    window.__run('session-paused', { status: sessionStatus }),
    window.__run('session-running', { exitedAt: null, status: 'running' }),
  ],
  ...other,
});

window.__seedConversations(window.__liveConversation(
  'suspended',
  [window.__turns.user('turn-live', Date.now(), 'LIVESWITCH_INITIAL_TEXT')],
  { sessions: [window.__run('session-paused', { exitedAt: null, status: 'suspended' })] },
));
