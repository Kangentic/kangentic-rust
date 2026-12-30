// A project with five finished tasks. A delete asks nothing.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.config.skipDeleteConfirm = true;
  state.projects.push({
    id: 'proj-bulk-fail-test', name: 'Bulk Fail Test', path: '/mock/bulk-fail-test', github_url: null,
    default_agent: 'claude', last_opened: now, created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({ ...lane, id: `lane-fail-${position}`, position, created_at: now });
  });
  const done = state.swimlanes.find((lane) => lane.name === 'Done').id;
  for (let position = 0; position < 5; position += 1) {
    state.archivedTasks.push({
      id: `archived-fail-${position}`, title: `Archived Task ${position}`, description: 'Was completed',
      swimlane_id: done, position, agent: 'claude', session_id: null, worktree_path: null, branch_name: null,
      pr_number: null, pr_url: null, base_branch: 'main', use_worktree: 1, labels: [], priority: 0, attachment_count: 0,
      archived_at: now, created_at: now, updated_at: now,
    });
  }
  return { currentProjectId: 'proj-bulk-fail-test' };
});
