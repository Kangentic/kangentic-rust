// Two projects, Alpha open and Beta not, and Command Terminals that run in them.
window.__mockPreConfigure(function (state) {
  var ts = new Date().toISOString();
  function addProject(id, name, path, position) {
    state.projects.push({
      id: id, name: name, path: path, github_url: null, default_agent: 'claude', group_id: null, position: position,
      last_opened: ts, created_at: ts,
    });
  }
  addProject('ct-proj-a', 'Project Alpha', '/mock/project-alpha', 0);
  addProject('ct-proj-b', 'Project Beta', '/mock/project-beta', 1);
  state.DEFAULT_SWIMLANES.forEach(function (lane, index) {
    state.swimlanes.push(Object.assign({}, lane, { id: 'ct-lane-' + index, position: index, created_at: ts }));
  });
  if (${HAS_AGENT}) {
    state.sessions.push({
      id: 'ct-agent-a', taskId: 'ct-task-agent-a', projectId: 'ct-proj-a', pid: 1001, status: 'running',
      shell: 'bash', cwd: '/mock/project-alpha', startedAt: ts, exitCode: null,
    });
    state.activityCache['ct-agent-a'] = 'idle';
  }
  ${TERMINALS}.forEach(function (terminal, index) {
    var id = 'ct-terminal-' + index;
    state.sessions.push({
      id: id, taskId: 'task-' + id, projectId: terminal[0], pid: 2001, status: 'running', shell: 'bash',
      cwd: '/mock/project', startedAt: ts, exitCode: null, transient: true,
      // The panel has a window only for a terminal in a slot, and the core gives one to each.
      commandTerminalSlot: 'slot-' + (index + 1),
    });
    if (terminal[1]) state.activityCache[id] = terminal[1];
  });
  return { currentProjectId: 'ct-proj-a' };
});
