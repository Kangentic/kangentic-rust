// A window of its own, beside the main one: what it shows, and the terminal that runs already.
window.__mockPreConfigure((state) => {
  state.sessions.push({
    id: 'session-running', taskId: 'session-running', projectId: 'project-panel', pid: 4002, status: 'running', shell: 'bash',
    cwd: '/mock/panel-project', startedAt: new Date().toISOString(), exitCode: null, resuming: false, transient: true,
    commandTerminalSlot: 'slot-1', commandTerminalBranch: 'main', commandTerminalLabel: ${LABEL},
  });
});
window.electronAPI.popOut.descriptor = ${SHOWN};
