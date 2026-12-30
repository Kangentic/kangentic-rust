// Two projects, a task for each entry, and a row of the Agent Monitor for each. A task of the other project is tagged, because the
// mock has one list of tasks for all.
window.__mockMonitorRows = ${SEED}.tasks.map((task) => ({
  sessionId: 'session-' + task.id,
  projectId: task.otherProject ? 'proj-monitor-writes-other' : 'proj-monitor-writes',
  projectName: task.otherProject ? 'Monitor Writes Other' : 'Monitor Writes Test',
  taskId: task.id, taskTitle: task.title, outputPeek: [], displayId: task.displayId,
  columnName: task.lane, commandTerminalBranch: null, labels: [], prUrl: null, prNumber: null, prState: null,
  agentName: 'claude', modelDisplayName: 'Opus 5', effort: 'medium', permissionMode: 'auto',
  startedAt: '2026-01-01T00:00:00.000Z', exitedAt: null,
  status: task.sessionStatus ?? 'running',
  activity: task.sessionStatus === 'suspended' ? null : 'thinking',
  activityReason: null, lastEvent: null, contextPercent: null, isolated: false, isCommandTerminal: false,
}));
window.__mockPreConfigure(function (state) {
  var seed = ${SEED};
  var timestamp = new Date().toISOString();
  state.projects.push({
    id: 'proj-monitor-writes', name: 'Monitor Writes Test', path: '/mock/monitor-writes',
    github_url: null, default_agent: 'claude', group_id: null, position: 0,
    last_opened: timestamp, created_at: timestamp,
  });
  state.projects.push({
    id: 'proj-monitor-writes-other', name: 'Monitor Writes Other', path: '/mock/monitor-writes-other',
    github_url: null, default_agent: 'claude', group_id: null, position: 1,
    last_opened: timestamp, created_at: timestamp,
  });
  if (seed.skipDeleteConfirm) state.config.skipDeleteConfirm = true;

  var laneIds = {};
  state.DEFAULT_SWIMLANES.forEach(function (swimlane, index) {
    var id = 'lane-mw-' + index;
    laneIds[swimlane.name] = id;
    state.swimlanes.push(Object.assign({}, swimlane, { id: id, position: index, created_at: timestamp }));
  });

  var positions = {};
  seed.tasks.forEach(function (entry, index) {
    var sessionId = entry.session ? 'session-' + entry.id : null;
    var paused = entry.session && entry.sessionStatus === 'suspended';
    positions[entry.lane] = (positions[entry.lane] || 0);
    state.tasks.push({
      id: entry.id, display_id: entry.displayId, title: entry.title, description: '',
      // A task of the other project is tagged, so the open board never lists it.
      projectId: entry.otherProject ? 'proj-monitor-writes-other' : undefined,
      swimlane_id: laneIds[entry.lane], position: positions[entry.lane],
      // A pause clears the task's session pointer and keeps the suspended row, as main does.
      agent: entry.session ? 'claude' : null, session_id: paused ? null : sessionId,
      worktree_path: entry.worktree ? '/mock/monitor-writes/.kangentic/worktrees/' + entry.id : null,
      branch_name: entry.worktree ? 'feature/' + entry.id : null,
      pr_number: null, pr_url: null, pr_state: null,
      base_branch: entry.worktree ? 'main' : null,
      use_worktree: entry.worktree ? 1 : 0,
      labels: [], priority: 0, attachment_count: 0, archived_at: entry.archived ? timestamp : null,
      automations_disabled: false, workflow_id: null, workflow_project_id: null,
      route_start_swimlane_id: null, route_last_swimlane_id: null, skipped_swimlane_ids: [],
      canvas_x: null, canvas_y: null, created_at: timestamp, updated_at: timestamp,
    });
    positions[entry.lane] += 1;
    if (entry.session) {
      state.sessions.push({
        id: sessionId, taskId: entry.id, projectId: entry.otherProject ? 'proj-monitor-writes-other' : 'proj-monitor-writes',
        pid: 9000 + index, status: paused ? 'suspended' : 'running', shell: 'bash', cwd: '/mock/monitor-writes',
        startedAt: timestamp, exitCode: null, resuming: false, agentSessionId: 'agent-' + entry.id,
      });
      if (!paused) state.activityCache[sessionId] = 'thinking';
    }
  });
  return { currentProjectId: 'proj-monitor-writes' };
});
