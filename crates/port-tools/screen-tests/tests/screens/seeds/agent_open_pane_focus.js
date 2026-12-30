// A project with the browser of Kangentic, and two tasks with an agent each.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  const path = '/mock/agent-focus-test';
  state.projects.push({
    id: 'proj-agent-focus', name: 'Agent Focus Test', path, github_url: null, default_agent: 'claude',
    last_opened: now, created_at: now,
  });
  state.projectConfigs[path] = { browser: { enabled: true } };

  const laneIds = {};
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    const id = 'lane-af-' + lane.name.toLowerCase().replace(/\s+/g, '-');
    laneIds[lane.name] = id;
    state.swimlanes.push({ ...lane, id, position, created_at: now });
  });

  const tasks = [
    ['task-focus-a', 'sess-focus-a', 'Focus Task A'],
    ['task-focus-b', 'sess-focus-b', 'Focus Task B'],
  ];
  tasks.forEach(([id, session, title], position) => {
    state.sessions.push({
      id: session, taskId: id, projectId: 'proj-agent-focus', pid: 9000 + position, status: 'running', shell: 'bash',
      cwd: path, startedAt: now, exitCode: null,
    });
    state.tasks.push({
      id, title, description: 'Focus arbitration fixture', swimlane_id: laneIds['Code Review'], position,
      agent: 'claude', session_id: session, worktree_path: null, branch_name: null, pr_number: null, pr_url: null,
      base_branch: 'main', archived_at: null, created_at: now, updated_at: now,
    });
  });
  return { currentProjectId: 'proj-agent-focus' };
});
