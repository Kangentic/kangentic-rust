// Two projects, Alpha open and Beta not, each with a task whose agent runs and waits.
window.__mockPreConfigure(function (state) {
  var ts = new Date().toISOString();
  state.DEFAULT_SWIMLANES.forEach(function (lane, index) {
    state.swimlanes.push(Object.assign({}, lane, { id: 'lane-warm-' + index, position: index, created_at: ts }));
  });
  [['a', 'Alpha', 2001], ['b', 'Beta', 2002]].forEach(function (entry, index) {
    var letter = entry[0];
    var name = entry[1];
    var project = 'proj-warm-' + letter;
    var path = '/mock/project-' + name.toLowerCase();
    state.projects.push({
      id: project, name: 'Project ' + name, path: path, github_url: null, default_agent: 'claude',
      last_opened: ts, created_at: ts,
    });
    state.sessions.push({
      id: 'sess-warm-' + letter, taskId: 'task-warm-' + letter, projectId: project, pid: entry[2], status: 'running',
      shell: 'bash', cwd: path, startedAt: ts, exitCode: null,
    });
    state.activityCache['sess-warm-' + letter] = 'idle';
    state.tasks.push({
      id: 'task-warm-' + letter, projectId: project, title: name + ' Task', description: '',
      swimlane_id: 'lane-warm-0', position: index, agent: null, session_id: 'sess-warm-' + letter,
      worktree_path: null, branch_name: null, pr_number: null, pr_url: null, base_branch: null, archived_at: null,
      created_at: ts, updated_at: ts,
    });
  });
  return { currentProjectId: 'proj-warm-a' };
});
