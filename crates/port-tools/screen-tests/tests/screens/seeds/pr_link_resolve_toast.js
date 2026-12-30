window.__mockPreConfigure(function (state) {
  var now = new Date().toISOString();
  var projectId = 'proj-pr-link-toast';
  var path = '/mock/pr-link-toast-test';
  state.projects.push({
    id: projectId, name: 'PR Link Toast Test', path: path, github_url: null, default_agent: 'claude', last_opened: now,
    created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach(function (lane, index) {
    var id = 'lane-' + lane.name.toLowerCase().replace(/\s+/g, '-');
    state.swimlanes.push(Object.assign({}, lane, { id: id, position: index, created_at: now }));
  });

  // Each has a running session, so its window opens with the header and not with the form.
  [
    {
      id: '', position: 0, title: 'PR Link Toast Task', branch_name: 'feature/pr-link-toast', pr_number: 5,
      pr_url: 'https://github.com/example/repo/pull/5', pr_state: 'open',
    },
    { id: '-pr-number', position: 2, title: 'PR Number Anchor Task', branch_name: null, pr_number: 42 },
    { id: '-no-anchor', position: 3, title: 'No Anchor Task', branch_name: 'feature/no-pr', pr_number: null },
  ].forEach(function (task, index) {
    var taskId = 'task-pr-link-toast' + task.id;
    var sessionId = 'sess-pr-link-toast' + task.id;
    state.sessions.push({
      id: sessionId, taskId: taskId, projectId: projectId, pid: 9999 - index, status: 'running', shell: 'bash', cwd: path,
      startedAt: now, exitCode: null,
    });
    state.tasks.push(Object.assign({
      description: '', swimlane_id: 'lane-code-review', agent: 'claude', session_id: sessionId, worktree_path: null,
      pushed_branch: null, pr_url: null, pr_state: null, base_branch: 'main', archived_at: null, created_at: now,
      updated_at: now,
    }, task, { id: taskId }));
  });
  return { currentProjectId: projectId };
});
