// Three agents at work, each with a card in the Agent Monitor: one task with a priority, one with a label, one with a pull request.
// Each agent has said something, so that only the labels decide whether the foot of a card has a line.
{
  const project = 'proj-monitor-priority';
  const row = (place, session, fields) => ({
    sessionId: session, projectId: project, projectName: 'Monitor Priority', taskId: `task-${session}`, outputPeek: [],
    columnName: 'Executing', commandTerminalBranch: null, labels: [], prUrl: null, prNumber: null, prState: null, agentName: 'claude',
    modelDisplayName: 'Sonnet 5', effort: 'medium', permissionMode: 'auto', startedAt: `2026-01-01T00:0${place}:00.000Z`,
    exitedAt: null, status: 'running', activity: 'thinking', activityReason: null, lastEvent: null, contextPercent: 10,
    isolated: false, isCommandTerminal: false, ...fields,
  });
  const rows = [
    row(0, '${PRIORITY}', { taskTitle: 'Install channels', displayId: 1040, priority: 3, modelDisplayName: 'Opus 5', contextPercent: 20 }),
    // A row can come without a priority at all.
    row(1, '${LABEL}', { taskTitle: 'Rename the base picker local', displayId: 1050, labels: ['bug'] }),
    row(2, '${PULL_REQUEST}', {
      taskTitle: 'Ship the pull request link', displayId: 1060, priority: 0, prUrl: 'https://github.com/owner/repo/pull/7', prNumber: 7,
      prState: 'open', prMergeReadiness: 'running',
    }),
  ];
  window.__mockMonitorRows = rows;
  window.__mockPreConfigure((state) => {
    const now = new Date().toISOString();
    state.config.showTaskNumbers = true;
    state.projects.push({
      id: project, name: 'Monitor Priority', path: '/mock/monitor-priority', github_url: null, default_agent: 'claude', last_opened: now,
      created_at: now,
    });
    state.DEFAULT_SWIMLANES.forEach((template, position) => {
      state.swimlanes.push({ ...template, id: `lane-monitor-priority-${position}`, position, created_at: now });
    });
    rows.forEach(({ sessionId, taskId }, place) => {
      state.sessions.push({
        id: sessionId, taskId, projectId: project, pid: 5301 + place, status: 'running', shell: 'bash', cwd: '/mock/monitor-priority',
        startedAt: now, exitCode: null,
      });
      state.activityCache[sessionId] = 'thinking';
      state.messageTrailCache[sessionId] = [{ uuid: `m-${sessionId}`, ts: 1, text: 'The tap works.' }];
    });
    return { currentProjectId: project };
  });
}
