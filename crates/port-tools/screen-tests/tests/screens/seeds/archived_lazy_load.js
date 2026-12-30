window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.projects.push({
    id: 'proj-archived-lazy-load', name: 'Archived Lazy Load Test', path: '/mock/archived-lazy-load-test',
    github_url: null, default_agent: 'claude', last_opened: now, created_at: now,
  });
  const laneIds = {};
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    const id = `lane-all-${lane.name.toLowerCase().replace(/\s+/g, '-')}`;
    laneIds[lane.name] = id;
    state.swimlanes.push({ ...lane, id, position, created_at: now });
  });
  // Each was finished a second before the one in front of it, so the newest is always the first.
  for (let index = 0; index < 20; index += 1) {
    state.archivedTasks.push({
      id: `arch-${index}`, title: `Archived Task ${index}`, description: `Completed task ${index}`,
      swimlane_id: laneIds.Done, position: 0, agent: 'claude', session_id: null, worktree_path: null, branch_name: null,
      pr_number: null, pr_url: null, base_branch: 'main', use_worktree: 0, labels: [], priority: 0, attachment_count: 0,
      archived_at: new Date(Date.now() - index * 1000).toISOString(), created_at: now, updated_at: now,
    });
  }
  return { currentProjectId: 'proj-archived-lazy-load' };
});
