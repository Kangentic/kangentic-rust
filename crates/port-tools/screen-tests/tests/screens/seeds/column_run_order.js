window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  for (const [id, name] of [['proj-run-order', 'Sample app'], ['proj-run-order-other', 'Docs site']]) {
    state.projects.push({ id, name, path: '/mock/' + id, github_url: null, default_agent: 'claude', last_opened: now, created_at: now });
  }
  // Short cards and no panel, so that the whole column is on the screen.
  state.config.cardDensity = 'compact';
  state.config.terminalPanelVisible = false;
  const lanes = {};
  state.DEFAULT_SWIMLANES
    .filter((lane) => ['To Do', 'Planning', 'Merge', 'Done'].includes(lane.name))
    .forEach((lane, position) => {
      lanes[lane.name] = 'lane-' + position;
      state.swimlanes.push({
        ...lane, id: 'lane-' + position, position, created_at: now, max_agents: lane.name === 'Merge' ? 1 : null,
      });
    });
  const add = (id, title, lane, position, status) => {
    if (status) {
      state.sessions.push({
        id: 'sess-' + id, taskId: id, projectId: 'proj-run-order', pid: null, status,
        suspendedBy: status === 'suspended' ? 'user' : null, shell: 'bash', cwd: '/mock/sample-app', startedAt: now, exitCode: null,
      });
    }
    state.tasks.push({
      id, display_id: state.tasks.length + 1, title, description: '', swimlane_id: lanes[lane], position, agent: 'claude',
      session_id: status ? 'sess-' + id : null, worktree_path: null, branch_name: null, pr_number: null, pr_url: null,
      base_branch: 'main', archived_at: null, created_at: now, updated_at: now,
    });
  };
  // The running card is the third, so a column drawn by position alone is wrong.
  add('next', 'Add CSV export', 'Merge', 0, 'queued');
  add('second', 'Fix login redirect', 'Merge', 1, 'queued');
  add('running', 'Migrate settings', 'Merge', 2, 'running');
  add('paused', 'Update the onboarding', 'Merge', 3, 'suspended');
  add('idle', 'Write release notes', 'Merge', 4, null);
  add('plain', 'Tidy imports', 'Planning', 0, null);
  add('mover-0', 'Rename the palette', 'Planning', 1, 'running');
  add('mover-1', 'Cache the avatars', 'Planning', 2, 'running');
  add('mover-2', 'Trim the bundle', 'Planning', 3, 'running');
  window.__runOrderSessions = state.sessions;
  return { currentProjectId: 'proj-run-order' };
});

// Keeps each slide of a card on the board. The card in the hand slides too, and is no card of the board.
window.__slides = [];
const originalAnimate = Element.prototype.animate;
Element.prototype.animate = function (keyframes, options) {
  if (this.matches('[data-swimlane-task-list] > [data-task-id]')) {
    window.__slides.push({ task: this.getAttribute('data-task-id'), duration: options?.duration });
  }
  return originalAnimate.call(this, keyframes, options);
};
