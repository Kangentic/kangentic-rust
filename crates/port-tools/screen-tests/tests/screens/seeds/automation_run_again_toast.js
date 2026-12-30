window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  const project = (id, name, path) => ({
    id, name, path, github_url: null, default_agent: 'claude', last_opened: now, created_at: now,
  });
  state.projects.push(project('proj-run-again', 'Run Again Test', '/mock/run-again-test'));
  // One to switch to.
  state.projects.push(project('proj-run-again-other', 'Run Again Elsewhere', '/mock/run-again-other'));
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({ ...lane, id: `lane-run-again-${position}`, position, created_at: now });
  });
  // The failed task is a real one, so that a click on the notice has something to open.
  state.tasks.push({
    id: 'task-run-again', title: 'Fix the drag ghost', description: 'The task the automation failed on',
    swimlane_id: state.swimlanes.find((lane) => lane.name === 'Code Review').id, position: 0, agent: 'claude',
    session_id: null, worktree_path: null, branch_name: null, pr_number: null, pr_url: null, base_branch: null,
    use_worktree: 0, labels: [], priority: 0, attachment_count: 0, archived_at: null, created_at: now, updated_at: now,
  });
  return { currentProjectId: 'proj-run-again' };
});
