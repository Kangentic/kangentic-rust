// A project with its usual columns and three tasks in the backlog, beside a sidebar of 400 pixels, which is the widest it can be.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.config.displayLanguage = 'en';
  state.config.hasAnsweredLanguageSuggestion = true;
  state.config.sidebar = { width: 400 };
  state.config.sidebarVisible = true;
  state.projects.push({
    id: 'remeasure-proj', name: 'remeasure-project', path: '/mock/remeasure-project', github_url: null, default_agent: 'claude',
    group_id: null, position: 0, last_opened: now, created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({ ...lane, id: `remeasure-lane-${position}`, position, created_at: now });
  });
  for (let index = 0; index < 3; index += 1) {
    state.backlogTasks.push({
      id: `remeasure-backlog-${index}`, title: `Backlog item ${index}`, description: '', priority: index, labels: ['telemetry'],
      position: index, assignee: null, due_date: null, item_type: null, external_id: null, external_source: null,
      external_url: null, sync_status: null, external_metadata: null, attachment_count: 0, created_at: now, updated_at: now,
    });
  }
  return { currentProjectId: 'remeasure-proj' };
});
