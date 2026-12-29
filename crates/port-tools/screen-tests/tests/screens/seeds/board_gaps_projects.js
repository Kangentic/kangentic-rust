window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  ['Alpha', 'Beta', 'Gamma'].forEach((name, position) => {
    state.projects.push({
      id: `proj-${name}`, name, path: `/mock/${name}`, github_url: null, position,
      default_agent: 'claude', last_opened: now, created_at: now,
    });
  });
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({ ...lane, id: `lane-${position}`, position, created_at: now });
  });
  state.tasks.push({
    id: 'task-open', display_id: 1, title: 'Window stays', description: '', swimlane_id: 'lane-0', position: 0,
    agent: null, session_id: null, worktree_path: null, branch_name: null, pr_number: null, pr_url: null,
    base_branch: null, use_worktree: 0, labels: [], priority: 0, attachment_count: 0, archived_at: null,
    created_at: now, updated_at: now,
  });
  for (let position = 1; position <= 60; position += 1) {
    state.backlogTasks.push({
      id: `backlog-${position}`, title: `Backlog row ${position}`, description: '', priority: 0, labels: [], position,
      assignee: null, due_date: null, item_type: null, external_id: null, external_source: null, external_url: null,
      sync_status: null, external_metadata: null, attachment_count: 0, created_at: now, updated_at: now,
    });
  }
  const hit = (id, title) => ({
    kind: 'backlog', projectId: 'proj-Alpha', projectName: 'Alpha', backlogId: id, backlogTitle: title,
    snippetField: 'title', snippet: title, matchStart: 0, matchEnd: 6,
  });
  return {
    currentProjectId: 'proj-Alpha',
    searchHits: [hit('backlog-18', 'Backlog row 18'), hit('backlog-gone', 'Backlog removed row')],
    memoryStatus: { indexingEnabled: true, semantic: 'disabled' },
  };
});
