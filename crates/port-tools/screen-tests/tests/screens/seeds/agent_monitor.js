// Two projects with a running agent each, a paused one and a Command Terminal, and their rows of the Agent Monitor. Only the first
// project is open. SETUP has what a case wants to be different:
// isAlone: only the first project, with its first task. rowCount: so many rows. patches: other fields of a row, by its session.
// isTracked: the row of the other project has the steps too. monitor: the saved view. hasLayout: a saved window with the first task.
// agents: other answers of the list of agents. isDetached: the page is the monitor's own window.
(() => {
  const setup = ${SETUP};
  const few = (list) => (setup.isAlone ? list.slice(0, 1) : list);
  const alpha = { projectId: 'proj-monitor-a', projectName: 'Monitor Alpha' };
  const beta = { projectId: 'proj-monitor-b', projectName: 'Monitor Beta' };

  window.__mockPreConfigure((state) => {
    const now = new Date().toISOString();
    for (const { projectId, projectName } of few([alpha, beta])) {
      state.projects.push({
        id: projectId, name: projectName, path: '/mock/' + projectId, github_url: null, default_agent: 'claude',
        last_opened: now, created_at: now,
      });
    }
    state.DEFAULT_SWIMLANES.forEach((lane, position) => {
      state.swimlanes.push({ ...lane, id: 'lane-monitor-' + position, position, created_at: now });
    });
    // A row opens the real window of its task, which looks the task and its session up.
    few([['task-a', 'Fix PTY capture race', 142], ['task-b', 'Landing copy pass', 7], ['task-c', 'Paused work', 9]])
      .forEach(([id, title, displayId], position) => {
        state.tasks.push({
          id, title, description: '', display_id: displayId, swimlane_id: 'lane-monitor-0', position, labels: [], priority: 0,
          run_mode: 'agent', archived_at: null, created_at: now, updated_at: now,
        });
      });
    few([['sess-working', 'task-a', alpha], ['sess-other-project', 'task-b', beta]])
      .forEach(([id, taskId, { projectId }], index) => {
        state.sessions.push({
          id, taskId, projectId, pid: 4200 + index, status: 'running', shell: 'bash', cwd: '/mock/' + projectId,
          startedAt: now, exitCode: null,
        });
      });

    Object.assign(state.config.monitor, setup.monitor);
    if (setup.hasLayout) {
      state.config.monitorWorkspace = {
        version: 1,
        windows: [{
          taskId: 'proj-monitor-a:task-a', kind: 'task-detail', title: 'Fix PTY capture race',
          geometry: { x: 0.1, y: 0.1, w: 0.5, h: 0.6 }, restoreGeometry: null, state: 'floating',
        }],
        tileTree: null, tileTreeRect: { x: 0, y: 0, w: 1, h: 1 }, focusedTaskId: null,
      };
    }
    return { currentProjectId: alpha.projectId };
  });

  const track = {
    steps: [
      { swimlaneId: 'lane-monitor-1', name: 'Planning', color: '#8b5cf6', icon: 'map', state: 'done', finishedAt: null },
      { swimlaneId: 'lane-monitor-4', name: 'Testing', color: '#06b6d4', icon: 'flask-conical', state: 'current', finishedAt: null },
      { swimlaneId: 'lane-monitor-5', name: 'Merge', color: '#f97316', icon: 'merge', state: 'ahead', finishedAt: null },
    ],
    ends: null, place: 'working',
  };
  const running = {
    outputPeek: [], commandTerminalBranch: null, priority: 0, labels: [], prUrl: null, prNumber: null, prState: null,
    agentName: 'claude', effort: null, permissionMode: null, exitedAt: null, status: 'running', activity: 'thinking',
    activityReason: null, lastEvent: null, contextPercent: null, isolated: false, isCommandTerminal: false,
  };
  const rows = [
    {
      // The only one with a label, a known context window and steps.
      ...running, ...alpha, sessionId: 'sess-working', taskId: 'task-a', taskTitle: 'Fix PTY capture race', displayId: 142,
      outputPeek: ['npm run typecheck', 'no errors'], columnName: 'Testing', labels: ['bug'], modelDisplayName: 'Opus 5',
      effort: 'xhigh', permissionMode: 'plan', startedAt: '2026-01-01T00:00:00.000Z', contextPercent: 62, track,
    },
    {
      ...running, ...beta, sessionId: 'sess-other-project', taskId: 'task-b', taskTitle: 'Landing copy pass', displayId: 7,
      columnName: 'Doing', modelDisplayName: 'Sonnet 5', effort: 'medium', permissionMode: 'auto',
      startedAt: '2026-01-01T00:02:00.000Z', workflow: { id: 'wf-monitor', title: 'Launch week', colorSlot: 2 },
      ...(setup.isTracked && { track }),
    },
    {
      ...running, ...alpha, sessionId: 'sess-paused', taskId: 'task-c', taskTitle: 'Paused work', displayId: 9,
      columnName: 'To Do', modelDisplayName: null, startedAt: '2026-01-01T00:03:00.000Z', status: 'suspended', activity: null,
    },
    {
      // It has no task, so no number and no column, and its title is the one the core gives it.
      ...running, ...beta, sessionId: 'sess-command-terminal', taskId: 'transient-1', taskTitle: 'Command Terminal 2',
      displayId: null, outputPeek: ['git status', 'nothing to commit'], columnName: '', commandTerminalBranch: 'main',
      modelDisplayName: 'Opus 5', startedAt: '2026-01-01T00:04:00.000Z', isCommandTerminal: true,
    },
  ];
  window.__mockMonitorRows = few(rows).slice(0, setup.rowCount).map((row) => ({ ...row, ...setup.patches?.[row.sessionId] }));

  if (setup.agents) window.__mockAgentListOverrides = setup.agents;
  if (setup.isDetached) window.electronAPI.popOut.descriptor = { kind: 'monitor', params: {} };
})();
