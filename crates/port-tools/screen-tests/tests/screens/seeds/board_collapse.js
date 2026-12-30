// One project with the default columns. CARDS is a list of titles with their column, and no column gets more than one of them.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  Object.assign(state.config, ${CONFIG});
  state.projects.push({
    id: 'proj-columns', name: 'Seeded Columns', path: '/mock/seeded-columns', github_url: null,
    default_agent: 'claude', last_opened: now, created_at: now,
  });
  const laneIds = {};
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    laneIds[lane.name] = 'lane-seeded-' + position;
    state.swimlanes.push({ ...lane, id: laneIds[lane.name], position, created_at: now });
  });
  ${CARDS}.forEach(([title, lane], index) => {
    state.tasks.push({
      id: 'task-seeded-' + index, display_id: index + 1, title, description: '', swimlane_id: laneIds[lane], position: 0,
      agent: 'claude', session_id: null, worktree_path: null, branch_name: null, base_branch: 'main', archived_at: null,
      created_at: now, updated_at: now, artifacts: [],
    });
  });
  for (let position = 0; position < ${ARCHIVED}; position += 1) {
    state.archivedTasks.push({
      id: 'task-archived-' + position, display_id: 100 + position, title: 'Archived ' + position, description: '',
      swimlane_id: laneIds.Done, position, agent: null, session_id: null, worktree_path: null, branch_name: null,
      pr_number: null, pr_url: null, pr_state: null, base_branch: null, use_worktree: null, attachment_count: 0,
      archived_at: now, created_at: now, updated_at: now,
    });
  }
  return { currentProjectId: 'proj-columns' };
});
