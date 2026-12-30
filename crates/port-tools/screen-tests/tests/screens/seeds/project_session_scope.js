// Two projects with one task each, whose agents run and wait. `more` can have:
// alphaDoes: what the agent of Project Alpha does in place of waiting. hasNoBetaTask: the board has only the task of Project Alpha.
// hasGamma: a third project without sessions. hasUsage: both agents have cost something.
// sessions: more of them in Project Alpha, each with what it `does`, and perhaps its `status`, `transient` or the title of its `task`.
(function () {
  var more = ${MORE};
  window.__mockPreConfigure(function (state) {
    var ts = new Date().toISOString();
    function addProject(id, name, path) {
      state.projects.push({
        id: id, name: name, path: path, github_url: null, default_agent: 'claude', last_opened: ts, created_at: ts,
      });
    }
    function addSession(id, taskId, letter, does, own) {
      state.sessions.push(Object.assign({
        id: id, taskId: taskId, projectId: 'proj-scope-' + letter, pid: 1001 + state.sessions.length, status: 'running',
        shell: 'bash', cwd: letter === 'a' ? '/mock/project-alpha' : '/mock/project-beta', startedAt: ts, exitCode: null,
      }, own));
      state.activityCache[id] = does;
    }
    function addTask(id, title, sessionId) {
      state.tasks.push({
        id: id, title: title, description: '', swimlane_id: 'lane-scope-0', position: state.tasks.length,
        agent: null, session_id: sessionId, worktree_path: null, branch_name: null, pr_number: null, pr_url: null,
        base_branch: null, archived_at: null, created_at: ts, updated_at: ts,
      });
    }
    addProject('proj-scope-a', 'Project Alpha', '/mock/project-alpha');
    addProject('proj-scope-b', 'Project Beta', '/mock/project-beta');
    if (more.hasGamma) addProject('proj-scope-c', 'Project Gamma', '/mock/project-gamma');
    state.DEFAULT_SWIMLANES.forEach(function (lane, index) {
      state.swimlanes.push(Object.assign({}, lane, { id: 'lane-scope-' + index, position: index, created_at: ts }));
    });
    addSession('sess-scope-a', 'task-scope-a', 'a', more.alphaDoes || 'idle');
    addSession('sess-scope-b', 'task-scope-b', 'b', 'idle');
    addTask('task-scope-a', 'Alpha Task', 'sess-scope-a');
    if (!more.hasNoBetaTask) addTask('task-scope-b', 'Beta Task', 'sess-scope-b');
    (more.sessions || []).forEach(function (one, index) {
      var own = {};
      if (one.status) own.status = one.status;
      if (one.transient) own.transient = true;
      addSession('sess-more-' + index, 'task-more-' + index, 'a', one.does, own);
      if (one.task) addTask('task-more-' + index, one.task, 'sess-more-' + index);
    });
    return { currentProjectId: 'proj-scope-a' };
  });
  if (!more.hasUsage) return;
  function usage(percentage, used, input, output, cost, duration) {
    return {
      model: { id: 'claude-sonnet', displayName: 'Claude Sonnet' },
      contextWindow: {
        usedPercentage: percentage, usedTokens: used, cacheTokens: 0, totalInputTokens: input, totalOutputTokens: output,
        contextWindowSize: 200000,
      },
      cost: { totalCostUsd: cost, totalDurationMs: duration },
    };
  }
  window.electronAPI.sessions.getUsage = async function () {
    return {
      'sess-scope-a': usage(25, 1500, 1000, 500, 0.05, 5000),
      'sess-scope-b': usage(50, 5000, 3000, 2000, 0.20, 10000),
    };
  };
})();
