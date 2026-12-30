// A project with some running agents, `sess-1` and on. Each has shown its first output.
(() => {
  const options = ${OPTIONS};
  window.__mockPreConfigure((state) => {
    const now = new Date().toISOString();
    state.projects.push({
      id: 'proj-panel', name: 'Panel', path: '/mock/panel', github_url: null, default_agent: 'claude',
      last_opened: now, created_at: now,
    });
    state.DEFAULT_SWIMLANES.forEach((lane, index) => {
      state.swimlanes.push({ ...lane, id: `lane-panel-${index}`, position: index, created_at: now });
    });
    const executing = state.swimlanes.find((lane) => lane.name === 'Executing');
    for (let number = 1; number <= options.agents; number += 1) {
      state.sessions.push({
        id: `sess-${number}`, taskId: `task-${number}`, projectId: 'proj-panel', pid: 7000 + number, status: 'running',
        shell: 'bash', cwd: options.folder ?? '/mock/panel', startedAt: now, exitCode: null,
      });
      state.activityCache[`sess-${number}`] = 'idle';
      state.tasks.push({
        id: `task-${number}`, display_id: number, title: `Task number ${number}`, description: '', swimlane_id: executing.id,
        position: number - 1, agent: 'claude', session_id: `sess-${number}`, worktree_path: options.folder ?? null,
        branch_name: null, pr_number: null, pr_url: null, base_branch: null, archived_at: null, created_at: now, updated_at: now,
      });
    }
    // Null is a panel whose height was never saved. Without the option it is the height that the mock has.
    if (options.panelHeight === null) delete state.config.terminal.panelHeight;
    else if (options.panelHeight !== undefined) state.config.terminal.panelHeight = options.panelHeight;
    if (options.panelVisible !== undefined) state.config.terminalPanelVisible = options.panelVisible;
    return { currentProjectId: 'proj-panel' };
  });
  window.__mockFirstOutputSessions = {};
  for (let number = 1; number <= options.agents; number += 1) window.__mockFirstOutputSessions[`sess-${number}`] = true;
})();
