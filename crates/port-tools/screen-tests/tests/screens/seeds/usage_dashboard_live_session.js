window.__mockPreConfigure((state) => {
  state.sessions.push({
    id: 'live-session-usage-1', taskId: 'task-live-usage-1', projectId: 'proj-usage-a', pid: 4242, status: 'running',
    shell: 'bash', cwd: '/mock/usage-a', startedAt: new Date().toISOString(), exitCode: null, resuming: false,
    isolatedSwimlaneId: null, agentSessionId: null,
  });
});
