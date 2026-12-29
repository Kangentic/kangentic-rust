
  window.__mockPreConfigure(function (state) {
    var ts = new Date().toISOString();
    state.sessions.push({
      id: '${SESSION_COMMAND_A_SECOND}', taskId: '${SESSION_COMMAND_A_SECOND}', projectId: '${PROJECT_A}', pid: null,
      status: 'running', shell: '/bin/bash', cwd: '/mock/${PROJECT_A}',
      startedAt: ts, exitCode: null, resuming: false, transient: true,
      commandTerminalSlot: 'slot-2', commandTerminalBranch: 'main',
      commandTerminalLabel: null, isolatedSwimlaneId: null, agentSessionId: null,
    });
    state.config.commandTerminalPanelByShape = { two: { x: 0, y: 0, w: 1, h: 1, maximized: false } };
  });
