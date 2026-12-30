// One terminal with a known session. With `__holdSpawn` it starts only when the test calls `__releaseSpawn`.
(() => {
  const { sessions } = window.electronAPI;
  const session = 'session-launch-overlay';
  const gate = window.__holdSpawn ? new Promise((resolve) => { window.__releaseSpawn = resolve; }) : Promise.resolve();
  sessions.spawnTransient = async (input) => {
    await gate;
    const slot = input.slot || 'slot-1';
    return {
      session: {
        id: session, taskId: session, projectId: input.projectId, pid: null, status: 'running', shell: '/bin/bash',
        cwd: '/mock/panel-project', startedAt: new Date().toISOString(), exitCode: null, resuming: false, transient: true,
        commandTerminalSlot: slot, commandTerminalBranch: 'main', commandTerminalLabel: null,
        isolatedSwimlaneId: null, agentSessionId: null,
      },
      slot,
      branch: 'main',
    };
  };
  // The page says how many bytes it is done with, once it has written them to the terminal or dropped them.
  window.__ackedBytes = {};
  sessions.ackData = (id, bytes) => { window.__ackedBytes[id] = (window.__ackedBytes[id] || 0) + bytes; };
})();
