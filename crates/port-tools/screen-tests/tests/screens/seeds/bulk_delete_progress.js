// A project with ten finished tasks. A delete asks nothing, and first reports three of them done. Then it waits until the test calls
// __finishDelete.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.config.skipDeleteConfirm = true;
  state.projects.push({
    id: 'proj-bulk-delete-progress', name: 'Bulk Delete Test', path: '/mock/bulk-delete-test', github_url: null,
    default_agent: 'claude', last_opened: now, created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({ ...lane, id: `lane-${position}`, position, created_at: now });
  });
  const done = state.swimlanes.find((lane) => lane.name === 'Done').id;
  for (let position = 0; position < 10; position += 1) {
    state.archivedTasks.push({
      id: `archived-task-${position}`, title: `Archived Task ${position}`, description: 'Was completed',
      swimlane_id: done, position, agent: 'claude', session_id: null, worktree_path: null, branch_name: null,
      pr_number: null, pr_url: null, base_branch: 'main', use_worktree: 1, labels: [], priority: 0, attachment_count: 0,
      archived_at: now, created_at: now, updated_at: now,
    });
  }
  return { currentProjectId: 'proj-bulk-delete-progress' };
});
(() => {
  const { tasks } = window.electronAPI;
  const listeners = [];
  const subscribe = tasks.onBulkDeleteProgress;
  tasks.onBulkDeleteProgress = (listener) => {
    listeners.push(listener);
    return subscribe(listener);
  };
  const original = tasks.bulkDelete;
  tasks.bulkDelete = async (ids, projectId) => {
    const finish = new Promise((resolve) => { window.__finishDelete = resolve; });
    for (const listener of listeners) listener({ completed: 3, total: ids.length, failures: [] });
    await finish;
    return original(ids, projectId);
  };
})();
