// A project with one board, and a project in a group with two: Features has one agent that works and one that waits, Bugfix has
// one that works and a paused task.
window.__mockProjectBoards = {
  'project-storefront': [{ id: 'board-features', name: 'Features' }, { id: 'board-bugfix', name: 'Bugfix' }],
};
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  // Wide enough for the paused count, which a list under 280px hides.
  state.config.sidebar = { width: 320 };
  state.config.openBoardByProject = ${OPEN_BOARD};
  state.projectGroups.push({ id: 'group-shop', name: 'Shop', position: 0, is_collapsed: false });
  [['project-storefront', 'storefront', 'group-shop'], ['project-blog', 'blog', null]].forEach(([id, name, group], position) => {
    state.projects.push({
      id, name, path: `/mock/${name}`, github_url: null, default_agent: 'claude', group_id: group, position, last_opened: now,
      created_at: now,
    });
  });
  const addColumns = (board, names) => names.forEach((name, position) => {
    const stock = state.DEFAULT_SWIMLANES.find((lane) => lane.name === name) ?? state.DEFAULT_SWIMLANES[1];
    state.swimlanes.push({
      ...stock, id: `${board}-${position}`, projectId: 'project-storefront', board_id: board, name, position, created_at: now,
    });
  });
  addColumns('board-features', ['To Do', 'Planning', 'Done']);
  addColumns('board-bugfix', ['To Do', 'Reproduce', 'Done']);
  const addTask = (id, number, title, column, activity, session = {}) => {
    state.tasks.push({
      id, display_id: number, projectId: 'project-storefront', title, description: '', swimlane_id: column, position: 0, agent: null,
      session_id: `${id}-session`, worktree_path: null, branch_name: null, pr_number: null, pr_url: null, base_branch: null,
      archived_at: null, created_at: now, updated_at: now,
    });
    state.sessions.push({
      id: `${id}-session`, taskId: id, projectId: 'project-storefront', pid: 100, status: 'running', shell: 'bash', cwd: '/mock/storefront',
      startedAt: now, exitCode: null, ...session,
    });
    if (activity) state.activityCache[`${id}-session`] = activity;
  };
  addTask('task-cart', 1, 'Build the cart', 'board-features-1', 'thinking');
  addTask('task-search', 2, 'Add search', 'board-features-1', 'idle');
  addTask('task-totals', 3, 'Fix totals', 'board-bugfix-1', 'thinking');
  addTask('task-login', 4, 'Fix login', 'board-bugfix-1', null, { status: 'suspended', suspendedBy: 'user', pid: null });
  return { currentProjectId: 'project-storefront' };
});
