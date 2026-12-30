window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.projects.push({
    id: 'proj-drag-intent', name: 'Keyboard Drag Intent Test', path: '/mock/keyboard-drag-intent-test',
    github_url: null, default_agent: 'claude', last_opened: now, created_at: now,
  });
  const laneIds = {};
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    laneIds[lane.name] = 'lane-' + position;
    state.swimlanes.push({ ...lane, id: laneIds[lane.name], position, created_at: now });
  });

  const task = (id, number, title, lane, more) => ({
    id, display_id: number, title, description: '', swimlane_id: laneIds[lane], position: 0, agent: null,
    session_id: null, worktree_path: null, branch_name: null, pr_number: null, pr_url: null, base_branch: null,
    archived_at: null, created_at: now, updated_at: now, ...more,
  });
  state.tasks.push(task('task-card', 1, 'Keyboard Intent Card', 'To Do', {}));
  // Its pull request is a button inside the card.
  state.tasks.push(task('task-pull-request', 3, 'Pull Request Intent Card', 'Code Review', {
    pr_number: 12, pr_url: 'https://github.com/example/kangentic/pull/12', pr_state: 'open',
  }));

  // A session that runs has its terminal in the bottom panel.
  if (${WITH_LIVE_SESSION}) {
    state.sessions.push({
      id: 'sess-live', taskId: 'task-live', projectId: 'proj-drag-intent', pid: 5001, status: 'running', shell: 'bash',
      cwd: '/mock/keyboard-drag-intent-test', startedAt: now, exitCode: null, resuming: false, isolatedSwimlaneId: null,
    });
    state.tasks.push(task('task-live', 2, 'Live Session Task', 'Executing', { agent: 'claude', session_id: 'sess-live' }));
    state.activityCache['sess-live'] = 'idle';
  }
  return { currentProjectId: 'proj-drag-intent' };
});
