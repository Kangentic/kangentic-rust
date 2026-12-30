// A window of its own for `owner`, which is the task or a place of the Command Terminal.
(() => {
  const { kind, owner, currentProjectId, hasAgent, hasAddress } = ${SETUP};
  const now = new Date().toISOString();
  const path = '/mock/popout-pane';
  const isTask = owner === 'task-popout-pane';
  window.__mockPreConfigure((state) => {
    const project = { github_url: null, default_agent: 'claude', last_opened: now, created_at: now };
    state.projects.push(
      { ...project, id: 'proj-popout-pane', name: 'Pop-out Pane Test', path },
      { ...project, id: 'proj-popout-other', name: 'Pop-out Other Project', path: '/mock/popout-other' },
    );
    state.projectConfigs[path] = { browser: { enabled: true } };
    state.DEFAULT_SWIMLANES.forEach((lane, position) => {
      state.swimlanes.push({ ...lane, id: 'lane-' + position, position, created_at: now });
    });
    const session = {
      projectId: 'proj-popout-pane', pid: 9996, status: 'running', shell: 'bash', cwd: path, startedAt: now, exitCode: null,
    };
    if (hasAgent && isTask) state.sessions.push({ ...session, id: 'sess-popout-pane', taskId: owner });
    if (hasAgent && !isTask) {
      state.sessions.push({
        ...session, id: 'sess-popout-command-terminal', taskId: 'sess-popout-command-terminal', transient: true,
        commandTerminalSlot: 'slot-1', commandTerminalBranch: 'main', commandTerminalLabel: null,
      });
    }
    // The task says its project, so that the mock leaves it out of the board while another project is open, as the core does.
    state.tasks.push({
      id: 'task-popout-pane', projectId: 'proj-popout-pane', title: 'Pop-out Pane Task', description: '',
      swimlane_id: state.swimlanes.find((lane) => lane.name === 'Code Review').id, position: 0, agent: 'claude',
      session_id: hasAgent && isTask ? 'sess-popout-pane' : null, worktree_path: null, branch_name: null, pr_number: null,
      pr_url: null, base_branch: 'main', archived_at: null, created_at: now, updated_at: now,
    });
    return { currentProjectId };
  });
  if (hasAddress) window.__mockBrowser.seedTaskUrl(owner, 'http://localhost:5173/');
  window.electronAPI.popOut.descriptor = { kind, params: { taskId: owner, projectId: 'proj-popout-pane' } };
})();
