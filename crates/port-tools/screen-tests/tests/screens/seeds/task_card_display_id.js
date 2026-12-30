// A finished task, which the Done list draws as a short card.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.archivedTasks.push({
    id: '${DONE_TASK}', display_id: 99, title: 'Compact Badge Task', description: null,
    swimlane_id: state.swimlanes.find((lane) => lane.name === 'Done').id, position: 0, agent: null, session_id: null,
    worktree_path: null, branch_name: null, pr_number: null, pr_url: null, base_branch: null, archived_at: now, created_at: now,
    updated_at: now,
  });
});
