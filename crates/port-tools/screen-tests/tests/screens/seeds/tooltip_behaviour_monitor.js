// One task whose session has ended, as the board and as the Agent Monitor get it.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.projects.push({
    id: 'project-one', name: 'Tip Monitor', path: '/mock/tip-monitor', github_url: null, default_agent: 'claude',
    last_opened: now, created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({ ...lane, id: `lane-${position}`, position, created_at: now });
  });
  state.tasks.push({
    id: 'task-one', title: 'Finished work', description: '', display_id: 11, swimlane_id: 'lane-0', position: 0, labels: [],
    priority: 0, run_mode: 'agent', archived_at: null, created_at: now, updated_at: now,
  });
  return { currentProjectId: 'project-one' };
});
window.__mockMonitorRows = [{
  sessionId: 'session-one', projectId: 'project-one', projectName: 'Tip Monitor', taskId: 'task-one', taskTitle: 'Finished work',
  outputPeek: [], displayId: 11, columnName: 'To Do', commandTerminalBranch: null, labels: [], prUrl: null, prNumber: null,
  prState: null, agentName: 'claude', modelDisplayName: 'Opus 5', effort: null, permissionMode: null,
  startedAt: '2026-01-01T00:00:00.000Z', exitedAt: '2026-01-01T00:30:00.000Z', status: 'exited', activity: null,
  activityReason: null, lastEvent: null, contextPercent: null, isolated: false, isCommandTerminal: false,
}];
