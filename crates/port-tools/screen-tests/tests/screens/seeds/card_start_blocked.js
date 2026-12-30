window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  const projectId = 'proj-start-blocked';
  // A row without a reason is a plain pause.
  const rows = [
    { task: 'task-worktree', status: 'suspended', reason: 'worktree-missing', exitCode: null, pausedBy: 'auto' },
    { task: 'task-taken', status: 'suspended', reason: 'worktree-taken', exitCode: null, pausedBy: 'system' },
    { task: 'task-folder', status: 'suspended', reason: 'folder-missing', exitCode: null, pausedBy: null },
    { task: 'task-never', status: 'suspended', reason: 'never-started', exitCode: null, pausedBy: null },
    { task: 'task-spawn', status: 'exited', reason: 'spawn-failed', exitCode: -1, pausedBy: null },
    { task: 'task-prompt', status: 'suspended', reason: 'prompt-too-long', exitCode: null, pausedBy: null },
    { task: 'task-shim', status: 'suspended', reason: 'shim-unreadable', exitCode: null, pausedBy: null },
    { task: 'task-host-live', status: 'exited', reason: 'host-terminal-live', exitCode: -1, pausedBy: null },
    { task: 'task-paused', status: 'suspended', exitCode: null, pausedBy: 'user' },
    { task: 'task-idle', status: 'suspended', exitCode: null, pausedBy: 'auto' },
    { task: 'task-resume-hang', status: 'suspended', exitCode: null, pausedBy: 'user' },
    { task: 'task-resume-fail', status: 'suspended', exitCode: null, pausedBy: 'user' },
    { task: 'task-system', status: 'suspended', exitCode: null, pausedBy: 'system' },
    { task: 'task-lowmem', status: 'suspended', exitCode: null, pausedBy: 'low_memory' },
  ];
  Object.assign(state.config, { cardDensity: '${DENSITY}' });
  state.projects.push({
    id: projectId, name: 'Start Blocked', path: '/mock/start-blocked', github_url: null,
    default_agent: 'claude', last_opened: now, created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({ ...lane, id: 'lane-sb-' + position, position, created_at: now });
  });
  const planning = state.swimlanes.find((lane) => lane.name === 'Planning').id;
  rows.forEach(({ task, status, reason, exitCode, pausedBy }, position) => {
    state.tasks.push({
      id: task, display_id: 1000 + position, title: 'Card ' + task, description: 'A task', swimlane_id: planning, position,
      agent: 'claude', session_id: null, worktree_path: null, branch_name: null, pr_number: null, pr_url: null,
      base_branch: 'main', use_worktree: 1, labels: [], priority: 0, attachment_count: 0, archived_at: null,
      created_at: now, updated_at: now,
    });
    state.sessions.push({
      id: 'session-' + task, taskId: task, projectId, pid: null, status, shell: 'bash', cwd: '/mock/start-blocked',
      startedAt: now, exitCode, resuming: false, agentSessionId: null, startBlockedReason: reason, suspendedBy: pausedBy,
    });
  });
  return { currentProjectId: projectId };
});
