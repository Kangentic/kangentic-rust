// A task and a Command Terminal, each with an agent and a page, and what the Agent Monitor shows of them.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.tasks.push({
    id: 'task-crash-a', title: 'Crash task', description: '', display_id: 31, swimlane_id: 'lane-cm-0', position: 0,
    labels: [], priority: 0, run_mode: 'agent', archived_at: null, created_at: now, updated_at: now,
  });
  const session = {
    projectId: 'proj-crash-marks', status: 'running', shell: 'bash', cwd: '/mock/crash-marks', startedAt: now, exitCode: null,
  };
  state.sessions.push({ ...session, id: 'sess-crash-a', taskId: 'task-crash-a', pid: 4301 });
  state.sessions.push({
    ...session, id: 'sess-crash-ct', taskId: 'transient-crash-1', pid: 4302, resuming: false, transient: true,
    commandTerminalSlot: 'slot-1', commandTerminalBranch: 'main', commandTerminalLabel: null,
  });
});
window.__mockMonitorRows = [
  {
    sessionId: 'sess-crash-a', taskId: 'task-crash-a', taskTitle: 'Crash task', displayId: 31, columnName: 'To Do',
    commandTerminalBranch: null, isCommandTerminal: false,
  },
  {
    sessionId: 'sess-crash-ct', taskId: 'transient-crash-1', taskTitle: 'Command Terminal 1', displayId: null, columnName: '',
    commandTerminalBranch: 'main', isCommandTerminal: true,
  },
].map((row) => ({
  ...row, projectId: 'proj-crash-marks', projectName: 'Crash Marks', outputPeek: [], priority: 0, labels: [],
  prUrl: null, prNumber: null, prState: null, agentName: 'claude', modelDisplayName: 'Opus 5', effort: null,
  permissionMode: null, startedAt: '2026-01-01T00:00:00.000Z', exitedAt: null, status: 'running', activity: 'thinking',
  activityReason: null, lastEvent: null, contextPercent: null, isolated: false, browserRunning: true,
}));
// The page of the task stopped before this window was there. Nobody listens yet, so the window can only read it when it loads.
window.__mockBrowser.emitCrashedSurfaces({ 'task-crash-a': 'crashed' });
