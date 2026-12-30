// Alpha has one card that the user paused and one that was paused while idle. Its card whose start was blocked and its archived one do not
// count. A Command Terminal runs there too, so the paused pair has something live before it. Beta has ten paused cards.
window.__mockPreConfigure(function (state) {
  var ts = '2026-12-01T10:00:00.000Z';
  var alpha = 'proj-paused-a';
  var beta = 'proj-paused-b';
  state.config.sidebar = { width: ${SIDEBAR_WIDTH} };
  [[alpha, 'Project Alpha'], [beta, 'Project Beta']].forEach(function (pair, index) {
    state.projects.push({
      id: pair[0], name: pair[1], path: '/mock/' + pair[0], github_url: null,
      default_agent: 'claude', last_opened: ts, created_at: ts, position: index,
    });
  });
  state.DEFAULT_SWIMLANES.forEach(function (lane, index) {
    state.swimlanes.push(Object.assign({}, lane, { id: 'lane-paused-' + index, position: index, created_at: ts }));
  });
  function addCard(projectId, id, displayId, title, laneIndex, position, session, archived) {
    state.tasks.push({
      id: id, display_id: displayId, projectId: projectId, title: title, description: '',
      swimlane_id: 'lane-paused-' + laneIndex, position: position, agent: null, session_id: session.id,
      worktree_path: null, branch_name: null, pr_number: null, pr_url: null, base_branch: null,
      archived_at: archived ? ts : null, created_at: ts, updated_at: ts,
    });
    state.sessions.push(Object.assign({
      taskId: id, projectId: projectId, pid: null, status: 'suspended',
      shell: 'bash', cwd: '/mock/' + projectId, startedAt: ts, exitCode: null,
    }, session));
  }
  addCard(alpha, 'task-a-user', 11, 'Paused by hand', 2, 0, { id: 'sess-a-user', suspendedBy: 'user' });
  addCard(alpha, 'task-a-idle', 12, 'Paused while it sat idle', 1, 0, { id: 'sess-a-idle', suspendedBy: 'auto' });
  addCard(alpha, 'task-a-blocked', 13, 'Never started', 1, 1, {
    id: 'sess-a-blocked', suspendedBy: 'system', startBlockedReason: 'worktree-missing',
  });
  addCard(alpha, 'task-a-archived', 14, 'Archived while paused', 1, 2, { id: 'sess-a-archived', suspendedBy: 'user' }, true);
  state.sessions.push({
    id: 'sess-a-terminal', taskId: 'task-sess-a-terminal', projectId: alpha, pid: 2001,
    status: 'running', shell: 'bash', cwd: '/mock/' + alpha, startedAt: ts, exitCode: null, transient: true,
  });
  for (var index = 0; index < 10; index++) {
    addCard(beta, 'task-b-' + index, 100 + index, 'Beta paused card ' + index, 1, index, { id: 'sess-b-' + index, suspendedBy: 'user' });
  }
  return { currentProjectId: alpha };
});
