window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.projects.push({
    id: 'rail-proj', name: 'Rail Project', path: '/mock/rail-project', github_url: null, default_agent: 'claude',
    group_id: null, position: 0, last_opened: now, created_at: now,
  });
  const laneIds = {};
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    const id = 'rail-lane-' + position;
    laneIds[lane.name] = id;
    state.swimlanes.push({ ...lane, id, position, created_at: now });
  });
  // A task with an agent, whose window can open and be maximized.
  state.sessions.push({
    id: 'rail-session', taskId: 'rail-task', projectId: 'rail-proj', pid: 9999, status: 'running', shell: 'bash',
    cwd: '/mock/rail-project', startedAt: now, exitCode: null,
  });
  state.tasks.push({
    id: 'rail-task', display_id: 1, title: 'Rail Task', description: 'A running task whose window opens maximized',
    swimlane_id: laneIds['Code Review'], position: 0, agent: 'claude', session_id: 'rail-session',
    worktree_path: '/mock/worktrees/rail', branch_name: 'feature/rail', pr_number: null, pr_url: null,
    base_branch: 'main', archived_at: null, created_at: now, updated_at: now,
  });
  // The id of the open project, or null.
  return { currentProjectId: ${OPEN_PROJECT} };
});
