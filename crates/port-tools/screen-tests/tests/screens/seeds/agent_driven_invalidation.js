// Two projects with the same columns and one task each. A test changes the lists through `__seed`, which are those the mock answers from.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  window.__seed = state;
  for (const [id, name, path] of [['proj-inv-a', 'Inv Alpha', '/mock/inv-alpha'], ['proj-inv-b', 'Inv Beta', '/mock/inv-beta']]) {
    state.projects.push({
      id, name, path, github_url: null, default_agent: 'claude', last_opened: now, created_at: now,
    });
  }
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({ ...lane, id: `inv-lane-${position}`, position, created_at: now });
  });
  for (const [id, title, projectId] of [['task-inv-a', 'Alpha Inv Task', 'proj-inv-a'], ['task-inv-b', 'Beta Inv Task', 'proj-inv-b']]) {
    state.tasks.push({
      id, title, projectId, description: '', swimlane_id: 'inv-lane-0', position: 0,
      agent: null, session_id: null, worktree_path: null, branch_name: null, pr_number: null, pr_url: null,
      base_branch: null, archived_at: null, created_at: now, updated_at: now,
    });
  }
  return { currentProjectId: 'proj-inv-a' };
});
