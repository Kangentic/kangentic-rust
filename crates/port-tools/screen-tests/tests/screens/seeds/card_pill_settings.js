// A project with a task in To Do, a finished one and a backlog item, each with a priority and labels. HAS_NO_KEYS: the settings are
// those of a user who has never seen the two switches.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.config.showTaskNumbers = true;
  if (${HAS_NO_KEYS}) {
    delete state.config.showTaskPriority;
    delete state.config.showTaskLabels;
  }
  state.projects.push({
    id: 'proj-card-pill-settings', name: 'Card Pill Settings', path: '/mock/card-pill-settings', github_url: null,
    default_agent: 'claude', last_opened: now, created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({ ...lane, id: 'lane-pill-settings-' + position, position, created_at: now });
  });
  const lane = (name) => state.swimlanes.find((candidate) => candidate.name === name).id;
  const task = {
    description: '', agent: null, session_id: null, worktree_path: null, branch_name: null, pr_number: null, pr_url: null,
    base_branch: null, archived_at: null, position: 0, created_at: now, updated_at: now,
  };
  state.tasks.push({
    ...task, id: 'task-labelled', display_id: 2001, title: 'Task with a meter and labels', swimlane_id: lane('To Do'),
    priority: 3, labels: ['ui', 'git'],
  });
  state.archivedTasks.push({
    ...task, id: 'task-done', display_id: 2002, title: 'Done task with labels', description: 'Finished work.',
    swimlane_id: lane('Done'), priority: 4, labels: ['git'], archived_at: now,
  });
  state.backlogTasks.push({
    id: 'backlog-pill-settings', title: 'Backlog item with pills', description: '', priority: 4, labels: ['bug', 'ui'],
    position: 0, assignee: null, due_date: null, item_type: null, external_id: null, external_source: null,
    external_url: null, sync_status: null, external_metadata: null, attachment_count: 0, created_at: now, updated_at: now,
  });
  return { currentProjectId: 'proj-card-pill-settings' };
});
