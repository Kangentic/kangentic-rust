// One project that is open, and a Command Terminal that starts without an agent.
(() => {
  const setup = ${SETUP};
  const path = '/mock/' + setup.projectId;
  window.__mockPreConfigure((state) => {
    const now = new Date().toISOString();
    state.projects.push({
      id: setup.projectId, name: setup.projectName, path, github_url: null, default_agent: 'claude', last_opened: now, created_at: now,
    });
    state.DEFAULT_SWIMLANES.forEach((lane, index) => {
      state.swimlanes.push({ ...lane, id: setup.projectId + '-lane-' + index, position: index, created_at: now });
    });
    if (setup.terminalFontSize !== null) state.config.terminal = { ...state.config.terminal, fontSize: setup.terminalFontSize };
    if (setup.linkClickTarget !== null) state.config.linkClickTarget = setup.linkClickTarget;
    if (setup.browserEnabled !== null) state.projectConfigs[path] = { browser: { enabled: setup.browserEnabled } };
    return { currentProjectId: setup.projectId };
  });
  window.electronAPI.sessions.spawnTransient = async (input) => {
    // The core names the place of the terminal, and its Browser pane belongs to that.
    const slot = input.slot || 'slot-1';
    return {
      session: {
        id: setup.sessionId, taskId: setup.sessionId, projectId: input.projectId, pid: null, status: 'running',
        shell: '/bin/bash', cwd: path, startedAt: new Date().toISOString(), exitCode: null, resuming: false,
        transient: true, commandTerminalSlot: slot,
      },
      slot,
      branch: 'main',
    };
  };
})();
