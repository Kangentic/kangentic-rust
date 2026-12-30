// One project with one finished task. Planning starts an agent, and To Do does not.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.projects.push({
    id: 'project-one', name: 'Unarchive Optimistic Test', path: '/mock/unarchive-optimistic-test', github_url: null,
    default_agent: 'claude', last_opened: now, created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({ ...lane, id: `lane-${position}`, position, created_at: now });
  });
  const lane = (name) => state.swimlanes.find((one) => one.name === name);
  lane('Planning').plan_exit_target_id = lane('Executing').id;
  state.archivedTasks.push({
    id: 'task-one', title: 'Archived Task For Optimistic Test', description: 'Was in Done, now being restored',
    swimlane_id: lane('Done').id, position: 0, agent: 'claude', session_id: null, worktree_path: null, branch_name: null,
    pr_number: null, pr_url: null, base_branch: 'main', use_worktree: 0, labels: [], priority: 0, attachment_count: 0,
    archived_at: now, created_at: now, updated_at: now,
  });
  return { currentProjectId: 'project-one' };
});
