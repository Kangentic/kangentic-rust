// A project with its usual columns, three tasks with labels, and as many in the backlog as the test says. The sidebar has 400 pixels, which
// is the widest it can be and leaves the bar over the board the least room.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.config.displayLanguage = '${LANGUAGE}';
  state.config.hasAnsweredLanguageSuggestion = true;
  state.config.sidebar = { width: 400 };
  state.config.sidebarVisible = true;
  // The name in the title bar may take half of the window. Only one that is so long gets near the buttons.
  const name = 'kangentic-platform-services-integration-workspace';
  state.projects.push({
    id: 'narrow-proj', name, path: `/mock/${name}`, github_url: null, default_agent: 'claude', group_id: null, position: 0,
    last_opened: now, created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({ ...lane, id: `narrow-lane-${position}`, position, created_at: now });
  });
  const toDo = state.swimlanes.find((lane) => lane.name === 'To Do');
  ['authentication', 'telemetry', 'regression'].forEach((label, index) => {
    state.tasks.push({
      id: `narrow-task-${index}`, title: `Task ${index}`, description: '', swimlane_id: toDo.id, position: index, agent: 'claude',
      session_id: null, worktree_path: null, branch_name: null, pr_number: null, pr_url: null, pr_state: null, base_branch: null,
      use_worktree: 0, labels: [label], priority: index, attachment_count: 0, archived_at: null, created_at: now, updated_at: now,
    });
  });
  for (let index = 0; index < ${BACKLOG_COUNT}; index += 1) {
    state.backlogTasks.push({
      id: `narrow-backlog-${index}`, title: `Backlog item ${index}`, description: '', priority: index, labels: ['telemetry'],
      position: index, assignee: null, due_date: null, item_type: null, external_id: null, external_source: null,
      external_url: null, sync_status: null, external_metadata: null, attachment_count: 0, created_at: now, updated_at: now,
    });
  }
  return { currentProjectId: 'narrow-proj' };
});
