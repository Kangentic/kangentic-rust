// Runs after the usual seed.
window.__mockPreConfigure(function (state) {
  var ts = '2026-12-01T10:00:00.000Z';
  var beta = 'proj-paused-b';
  state.projects.find(function (project) { return project.id === beta; }).name = 'acme-website-operations-dashboard';
  ['suspended', 'thinking', 'idle'].forEach(function (kind) {
    var isPaused = kind === 'suspended';
    for (var index = 0; index < 100; index++) {
      var id = kind + '-' + index;
      state.tasks.push({
        id: 'task-crowd-' + id, display_id: 1000 + state.tasks.length, projectId: beta, title: 'Crowd ' + id, description: '',
        swimlane_id: 'lane-paused-1', position: state.tasks.length, agent: null, session_id: 'sess-crowd-' + id,
        worktree_path: null, branch_name: null, pr_number: null, pr_url: null, base_branch: null,
        archived_at: null, created_at: ts, updated_at: ts,
      });
      state.sessions.push({
        id: 'sess-crowd-' + id, taskId: 'task-crowd-' + id, projectId: beta, pid: null,
        status: isPaused ? 'suspended' : 'running', suspendedBy: isPaused ? 'user' : undefined,
        shell: 'bash', cwd: '/mock/' + beta, startedAt: ts, exitCode: null,
      });
      if (!isPaused) state.activityCache['sess-crowd-' + id] = kind;
    }
  });
  return { currentProjectId: 'proj-paused-a' };
});
