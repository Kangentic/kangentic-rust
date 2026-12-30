// One task in Code Review without a session, so the button to its conversation is off.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.projects.push({
    id: 'proj-hover-tip', name: 'Hover Tip', path: '/mock/hover-tip', github_url: null, default_agent: 'claude',
    last_opened: now, created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({ ...lane, id: `lane-hover-tip-${position}`, position, created_at: now });
  });
  state.tasks.push({
    id: 'task-hover-tip', title: 'Hover tip task', description: '',
    swimlane_id: state.swimlanes.find((lane) => lane.name === 'Code Review').id, position: 0, agent: null, session_id: null,
    worktree_path: null, branch_name: null, pr_number: null, pr_url: null, base_branch: null, archived_at: null,
    created_at: now, updated_at: now,
  });
  return { currentProjectId: 'proj-hover-tip' };
});
