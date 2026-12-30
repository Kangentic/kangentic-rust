// One project, with an agent that runs for a task or with none.
window.__mockPreConfigure(function (state) {
  var ts = new Date().toISOString();
  state.projects.push({
    id: 'proj-move', name: '${NAME}', path: '/mock/projects/${NAME}',
    github_url: null, default_agent: 'claude', last_opened: ts, created_at: ts,
  });
  state.DEFAULT_SWIMLANES.forEach(function (lane, index) {
    state.swimlanes.push(Object.assign({}, lane, { id: 'lane-move-' + index, position: index, created_at: ts }));
  });
  if (${HAS_SESSION}) {
    state.sessions.push({
      id: 'sess-move', taskId: 'task-move', projectId: 'proj-move', pid: 2001,
      status: 'running', shell: 'bash', cwd: '/mock/projects/${NAME}', startedAt: ts, exitCode: null,
    });
    state.activityCache['sess-move'] = 'idle';
    state.tasks.push({
      id: 'task-move', title: 'Refactor the parser', description: '', swimlane_id: 'lane-move-1',
      position: 0, agent: null, session_id: 'sess-move', worktree_path: null, branch_name: null,
      pr_number: null, pr_url: null, base_branch: null, archived_at: null, created_at: ts, updated_at: ts,
    });
  }
  return { currentProjectId: 'proj-move' };
});
