(setup) => {
  const now = new Date().toISOString();
  window.__mockPreConfigure((state) => {
    setup.projects.forEach(([id, name]) => {
      state.projects.push({
        id, name, path: '/mock/' + id, github_url: null, default_agent: 'claude', last_opened: now, created_at: now,
      });
    });
    state.DEFAULT_SWIMLANES.forEach((lane, position) => {
      state.swimlanes.push({ ...lane, id: 'lane-' + position, position, created_at: now });
    });
    const running = {
      projectId: setup.projects[0][0], status: 'running', shell: 'bash', cwd: '/mock/project', startedAt: now,
      exitCode: null, resuming: false,
    };
    // A task whose agent waits for the user. Its terminal is in the panel at the bottom, and is no Command Terminal.
    if (setup.hasAgent) {
      state.sessions.push({ ...running, id: 'sess-task-1', taskId: 'task-1', pid: 2001 });
      state.activityCache['sess-task-1'] = 'idle';
      state.tasks.push({
        id: 'task-1', title: 'Regular Task', description: '', swimlane_id: 'lane-0', position: 0, agent: null,
        session_id: 'sess-task-1', worktree_path: null, branch_name: null, pr_number: null, pr_url: null,
        base_branch: null, archived_at: null, created_at: now, updated_at: now,
      });
    }
    (setup.terminals || []).forEach(({ activity, ...terminal }, place) => {
      state.sessions.push({ ...running, taskId: terminal.id, pid: 3001 + place, transient: true, ...terminal });
      if (activity) state.activityCache[terminal.id] = activity;
    });
    return { currentProjectId: setup.projects[0][0] };
  });
  if (setup.config) window.electronAPI.config.set(setup.config);
  if (setup.isRestoreHeld) {
    window.__mockCommandTerminalRestoreGate = new Promise((resolve) => { window.__releaseRestore = resolve; });
  }
  // The sessions are multi-transient-1, multi-transient-2 and so on. The mock's own list does not have them, so a Stop
  // brings no push from it, and the answer names no slot.
  if (setup.isNumbered) {
    let started = 0;
    window.electronAPI.sessions.spawnTransient = async (input) => {
      started += 1;
      const id = 'multi-transient-' + started;
      const session = {
        id, taskId: id, projectId: input.projectId, pid: null, status: 'running', shell: '/bin/bash',
        cwd: '/mock/project', startedAt: new Date().toISOString(), exitCode: null, resuming: false, transient: true,
        isolatedSwimlaneId: null, agentSessionId: null,
      };
      return { session, branch: 'main' };
    };
  }
}
