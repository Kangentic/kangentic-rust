window.__mockPreConfigure(function (state) {
  var now = new Date().toISOString();
  var projectId = 'proj-pr-link';
  var path = '/mock/pr-link-test';
  state.projects.push({
    id: projectId, name: 'PR Link Test', path: path, github_url: null, default_agent: 'claude', last_opened: now,
    created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach(function (lane, index) {
    var id = 'lane-' + lane.name.toLowerCase().replace(/\s+/g, '-');
    state.swimlanes.push(Object.assign({}, lane, { id: id, position: index, created_at: now }));
  });

  function addTask(task) {
    state.tasks.push(Object.assign({
      description: '', swimlane_id: 'lane-testing', agent: 'claude', session_id: null, worktree_path: null,
      branch_name: 'feature/pr-' + task.pr_number, pr_url: 'https://github.com/owner/repo/pull/' + task.pr_number,
      pr_state: 'open', base_branch: 'main', archived_at: null, created_at: now, updated_at: now,
    }, task));
    // With a running session the window opens with its header and not with the form.
    if (!task.session_id) return;
    state.sessions.push({
      id: task.session_id, taskId: task.id, projectId: projectId, pid: 9999 - state.sessions.length, status: 'running',
      shell: 'bash', cwd: path, startedAt: now, exitCode: null,
    });
  }

  // Alone in its column. Nobody has judged it, which reads as open.
  addTask({
    id: 'task-pr-link', title: 'PR Link Task', swimlane_id: 'lane-code-review', position: 0, session_id: 'sess-pr-link',
    worktree_path: '/mock/worktrees/pr-link', pr_number: 287, pr_merge_readiness: null,
  });
  // This one has only the number of its pull request, and no branch.
  addTask({
    id: 'task-readiness-ready', title: 'Readiness ready open', position: 0, session_id: 'sess-readiness-ready',
    branch_name: null, pr_number: 301, pr_merge_readiness: 'ready',
  });
  ['blocked', 'conflicting', 'unknown', 'stale-merged', 'queued', 'running', 'failing'].forEach(function (name, index) {
    var isMerged = name === 'stale-merged';
    addTask({
      id: 'task-readiness-' + name, title: 'Readiness ' + name, position: index + 1, pr_number: 302 + index,
      pr_state: isMerged ? 'merged' : 'open', pr_merge_readiness: isMerged ? 'ready' : name,
    });
  });
  // Its host has no sign-in.
  var bitbucket = 'https://bitbucket.org/acme/web/pull-requests/309';
  addTask({
    id: 'task-pr-sign-in-missing', title: 'Bitbucket PR, not connected', position: 8, pr_number: 309, pr_url: bitbucket,
    pr_merge_readiness: null,
  });
  window.__mockPrSignInsMissing = { [bitbucket]: 'Bitbucket' };
  return { currentProjectId: projectId };
});
