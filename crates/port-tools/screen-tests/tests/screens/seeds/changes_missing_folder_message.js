window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.projects.push({
    id: 'proj-missing-folder', name: 'Missing Folder Test', path: '/mock/missing-folder', github_url: null,
    default_agent: 'claude', last_opened: now, created_at: now,
  });
  const laneOf = (name) => `lane-missing-folder-${name.toLowerCase().replace(/\s+/g, '-')}`;
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({ ...lane, id: laneOf(lane.name), position, created_at: now });
  });
  // The session is suspended, so the window shows the changes without a terminal.
  state.sessions.push({
    id: 'sess-missing-folder', taskId: 'task-missing-folder', projectId: 'proj-missing-folder', pid: null,
    status: 'suspended', shell: 'bash', cwd: '/mock/missing-folder', startedAt: now, exitCode: null, resuming: false,
  });
  state.tasks.push({
    id: 'task-missing-folder', title: 'Missing Folder Task', description: 'Changes panel first load is refused',
    swimlane_id: laneOf('Executing'), position: 0, agent: 'claude', session_id: null, worktree_path: null,
    branch_name: null, pr_number: null, pr_url: null, base_branch: null, labels: [], priority: 0, archived_at: null,
    created_at: now, updated_at: now,
  });
  return { currentProjectId: 'proj-missing-folder' };
});
