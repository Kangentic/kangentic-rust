// The Agent Monitor in a window of its own, with one agent that runs.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.projects.push({
    id: 'project-pop-out', name: 'Pop-out Mouse', path: '/mock/pop-out-mouse', github_url: null, default_agent: 'claude',
    last_opened: now, created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach((template, position) => {
    state.swimlanes.push({ ...template, id: `lane-${position}`, position, created_at: now });
  });
  state.tasks.push({
    id: 'task-pop-out', title: 'Pop-out terminal', description: '', display_id: 3, swimlane_id: 'lane-2', position: 0, labels: [],
    priority: 0, run_mode: 'agent', archived_at: null, created_at: now, updated_at: now,
  });
  state.sessions.push({
    id: 'session-pop-out', taskId: 'task-pop-out', projectId: 'project-pop-out', pid: 4300, status: 'running', shell: 'bash',
    cwd: '/mock/pop-out-mouse', startedAt: now, exitCode: null,
  });
  return { currentProjectId: 'project-pop-out' };
});
window.__mockMonitorRows = [{
  sessionId: 'session-pop-out', projectId: 'project-pop-out', projectName: 'Pop-out Mouse', taskId: 'task-pop-out',
  taskTitle: 'Pop-out terminal', outputPeek: [], displayId: 3, columnName: 'Executing', commandTerminalBranch: null, labels: [],
  prUrl: null, prNumber: null, prState: null, agentName: 'claude', modelDisplayName: 'Haiku 5.5', effort: 'low',
  permissionMode: 'acceptEdits', startedAt: '2026-01-01T00:00:00.000Z', exitedAt: null, status: 'running', activity: 'idle',
  activityReason: null, lastEvent: null, contextPercent: null, isolated: false, isCommandTerminal: false,
}];
// What the core tells a window that it opened for the Monitor.
window.electronAPI.popOut.descriptor = { kind: 'monitor', params: {} };
