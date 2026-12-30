window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  const project = 'proj-popover-clip';
  state.projects.push({
    id: project, name: 'Popover Clip Test', path: '/mock/popover-clip', github_url: null, default_agent: 'claude', last_opened: now,
    created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach((template, position) => {
    const id = `lane-${template.name.toLowerCase().replace(/\s+/g, '-')}`;
    state.swimlanes.push({ ...template, id, position, created_at: now });
  });
  state.backlogTasks.push({
    id: 'backlog-popover', title: 'Promote Popover Clip Task', description: 'It waits in the backlog.', priority: 0, labels: [],
    position: 0, assignee: null, due_date: null, item_type: null, external_id: null, external_source: null, external_url: null,
    sync_status: null, external_metadata: null, attachment_count: 0, created_at: now, updated_at: now,
  });
  state.archivedTasks.push({
    id: 'task-popover', title: 'Restore Popover Clip Task', description: 'It is done.', swimlane_id: 'lane-done', position: 0,
    agent: 'claude', session_id: null, worktree_path: null, branch_name: null, pr_number: null, pr_url: null, pr_state: null,
    base_branch: 'main', use_worktree: 0, labels: [], priority: 0, attachment_count: 0, archived_at: now, created_at: now,
    updated_at: now,
  });
  return { currentProjectId: project };
});

(() => {
  const { backlog, tasks } = window.electronAPI;
  const { promote } = backlog;
  window.__promoted = [];
  backlog.promote = async (input) => {
    window.__promoted.push({ backlogTaskIds: input.backlogTaskIds, targetSwimlaneId: input.targetSwimlaneId });
    return promote(input);
  };
  const { unarchive } = tasks;
  window.__restored = [];
  tasks.unarchive = async (input) => {
    window.__restored.push({ id: input.id, targetSwimlaneId: input.targetSwimlaneId });
    return unarchive(input);
  };
})();
