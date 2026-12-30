window.__copied = [];
Object.defineProperty(navigator, 'clipboard', {
  configurable: true,
  value: {
    writeText: (text) => { window.__copied.push(text); return Promise.resolve(); },
    readText: () => Promise.resolve(''),
  },
});
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.projects.push({
    id: 'proj-gaps-cards', name: 'Card Gaps', path: '/mock/card-gaps', github_url: null,
    default_agent: 'claude', last_opened: now, created_at: now,
  });
  // Planning stands before To Do, so the first column on screen is not To Do.
  const lanes = state.DEFAULT_SWIMLANES;
  const first = ['Planning', 'To Do'].map((name) => lanes.find((lane) => lane.name === name));
  [...first, ...lanes.filter((lane) => !first.includes(lane))].forEach((lane, position) => {
    state.swimlanes.push({ ...lane, id: `lane-${lane.name.replace(/ /g, '-')}`, position, created_at: now });
  });
  const addTask = (id, number, title, lane, position) => {
    state.tasks.push({
      id, display_id: number, title, description: '', swimlane_id: `lane-${lane}`, position,
      agent: null, session_id: null, worktree_path: null, branch_name: null, pr_number: null, pr_url: null,
      base_branch: null, use_worktree: 0, labels: [], priority: 0, attachment_count: 0, archived_at: null,
      created_at: now, updated_at: now,
    });
  };
  addTask('task-first', 41, 'First card', 'To-Do', 0);
  addTask('task-second', 42, 'Second card', 'To-Do', 1);
  addTask('task-mover', 43, 'Moved elsewhere', 'Planning', 0);
  return { currentProjectId: 'proj-gaps-cards' };
});
