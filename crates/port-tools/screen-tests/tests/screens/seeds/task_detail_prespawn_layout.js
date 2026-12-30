// One task in Planning, with a description and no session.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.projects.push({
    id: 'proj-prespawn-layout', name: 'PreSpawn Layout Test', path: '/mock/prespawn-layout', github_url: null,
    default_agent: 'claude', last_opened: now, created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({ ...lane, id: `lane-prespawn-${position}`, position, created_at: now });
  });
  state.tasks.push({
    id: 'task-prespawn-layout', title: 'PreSpawn Layout Task', description: 'Its bar stays at the bottom',
    swimlane_id: state.swimlanes.find((lane) => lane.name === 'Planning').id, position: 0, agent: 'claude', session_id: null,
    worktree_path: null, branch_name: null, pr_number: null, pr_url: null, base_branch: 'main', labels: [], priority: 0,
    archived_at: null, created_at: now, updated_at: now,
  });
  return { currentProjectId: 'proj-prespawn-layout' };
});
