window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.projects.push({
    id: 'proj-archived-context-menu', name: 'Archived Context Menu Test', path: '/mock/archived-context-menu-test',
    github_url: null, default_agent: 'claude', last_opened: now, created_at: now,
  });
  const laneIds = {};
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    const id = 'lane-acm-' + lane.name.toLowerCase().replace(/\s+/g, '-');
    laneIds[lane.name] = id;
    state.swimlanes.push({ ...lane, id, position, created_at: now });
  });
  const taskId = 'task-archived-context-menu';
  // The branch of a task that still has its work tree, or null.
  const branch = ${BRANCH};
  state.archivedTasks.push({
    id: taskId, title: 'Archived Task For Context Menu', description: 'Was completed; testing right-click menu',
    swimlane_id: laneIds.Done, position: 0, agent: 'claude', session_id: null,
    worktree_path: branch === null ? null : '/mock/worktrees/' + branch, branch_name: branch,
    pr_number: null, pr_url: null, base_branch: 'main', use_worktree: branch === null ? 0 : 1, labels: [], priority: 0,
    attachment_count: 0, archived_at: now, created_at: now, updated_at: now,
  });
  // One session of the past, so that there is a conversation to open.
  const session = {
    sessionId: 'sess-acm', agentName: 'Claude Code', startedAt: now, exitedAt: now, isolatedSwimlaneId: null,
    status: 'exited',
  };
  return {
    currentProjectId: 'proj-archived-context-menu',
    transcriptSessionsByTask: branch === null ? { [taskId]: [session] } : {},
  };
});

// Keeps what the page asks the core to delete and to restore.
(() => {
  const { tasks } = window.electronAPI;
  const { delete: deleteTask, unarchive } = tasks;
  window.__taskDeleteCalls = [];
  window.__taskUnarchiveCalls = [];
  tasks.delete = async (id) => {
    window.__taskDeleteCalls.push(id);
    return deleteTask(id);
  };
  tasks.unarchive = async (input) => {
    window.__taskUnarchiveCalls.push({ id: input.id, targetSwimlaneId: input.targetSwimlaneId });
    return unarchive(input);
  };
})();
