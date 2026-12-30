// The open project of the graph, with a board. Of its twenty finished tasks the oldest is that of the first conversation on the map.
// The board loads only the newest few, so it does not have that one yet.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.projects.push({
    id: 'project-1',
    name: 'Memory Project',
    path: '/mock/memory-project',
    github_url: null,
    default_agent: 'claude',
    last_opened: now,
    created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({ ...lane, id: `lane-memory-${position}`, position, created_at: now });
  });
  const done = state.DEFAULT_SWIMLANES.findIndex((lane) => lane.role === 'done');
  for (let index = 0; index < 20; index += 1) {
    const isOldest = index === 19;
    state.archivedTasks.push({
      id: isOldest ? 'task-0' : `finished-${index}`,
      display_id: 900 + index,
      title: isOldest ? 'Conversation 0' : `Finished ${index}`,
      description: '',
      swimlane_id: `lane-memory-${done}`,
      position: 0,
      agent: 'claude',
      session_id: null,
      worktree_path: null,
      branch_name: null,
      pr_number: null,
      pr_url: null,
      base_branch: 'main',
      use_worktree: 0,
      labels: [],
      priority: 0,
      attachment_count: 0,
      archived_at: new Date(Date.now() - index * 60000).toISOString(),
      created_at: now,
      updated_at: now,
    });
  }
  return { currentProjectId: 'project-1' };
});
