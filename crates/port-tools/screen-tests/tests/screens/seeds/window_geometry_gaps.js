// Three tasks with an agent that runs, and one in To Do whose window opens on its form.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.config.hotkeyOverrides = ${HOTKEYS};
  state.projects.push({
    id: 'proj-window-gaps', name: 'Window Gaps', path: '/mock/window-gaps', github_url: null, default_agent: 'claude',
    last_opened: now, created_at: now,
  });
  state.projectConfigs['/mock/window-gaps'] = { browser: { enabled: ${HAS_BROWSER} } };
  const lanes = {};
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    lanes[lane.name] = `lane-${position}`;
    state.swimlanes.push({ ...lane, id: lanes[lane.name], position, created_at: now });
  });
  const addTask = (id, title, lane, position, session) => {
    state.tasks.push({
      id, title, description: 'Seeded task', swimlane_id: lanes[lane], position, agent: session ? 'claude' : null, session_id: session,
      worktree_path: null, branch_name: null, pr_number: null, pr_url: null, base_branch: null, labels: [], priority: 0,
      archived_at: null, created_at: now, updated_at: now,
    });
    if (!session) return;
    state.sessions.push({
      id: session, taskId: id, projectId: 'proj-window-gaps', pid: 1000 + position, status: 'running', shell: 'bash',
      cwd: '/mock/window-gaps', startedAt: now, exitCode: null, resuming: false,
    });
    state.activityCache[session] = 'idle';
  };
  addTask('task-first', 'First window task', 'Executing', 0, 'session-first');
  addTask('task-second', 'Second window task', 'Executing', 1, 'session-second');
  addTask('task-third', 'Third window task', 'Executing', 2, 'session-third');
  addTask('task-to-do', 'Edit form task', 'To Do', 0, null);
  return { currentProjectId: 'proj-window-gaps' };
});
