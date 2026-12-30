// One task with an agent in the state the test asks for, and a Command Terminal when it names a state for that too.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  const project = 'proj-mark-test';
  const session = 'sess-mark-test';
  const task = 'task-mark-test';
  const path = '/mock/mark-test';
  const reason = ${REASON};
  const terminalActivity = ${TERMINAL_ACTIVITY};
  state.projects.push({
    id: project, name: 'Mark Test', path, github_url: null, default_agent: 'claude', last_opened: now, created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({
      id: 'lane-mark-' + position, name: lane.name, role: lane.role, color: lane.color, icon: lane.icon, is_archived: lane.is_archived,
      permission_strategy: lane.permission_strategy ?? null, auto_spawn: lane.auto_spawn ?? false, position, created_at: now,
    });
  });
  const executing = state.swimlanes.find((lane) => lane.name === 'Executing');
  state.sessions.push({
    id: session, taskId: task, projectId: project, pid: 9999, status: 'running', shell: 'bash', cwd: path, startedAt: now, exitCode: null,
  });
  state.activityCache[session] = ${ACTIVITY};
  if (reason !== null) state.activityReasonCache[session] = reason;
  if (terminalActivity !== null) {
    const terminal = 'sess-mark-terminal';
    state.sessions.push({
      id: terminal, taskId: 'task-' + terminal, projectId: project, pid: 8888, status: 'running', shell: 'bash', cwd: path,
      startedAt: now, exitCode: null, transient: true,
    });
    state.activityCache[terminal] = terminalActivity;
  }
  state.tasks.push({
    id: task, title: 'Mark Test Task', description: '', swimlane_id: executing.id, position: 0, agent: 'claude',
    model_override: null, effort_override: null, session_id: session, worktree_path: null, branch_name: null, pr_number: null,
    pr_url: null, base_branch: null, archived_at: null, created_at: now, updated_at: now,
  });
  return { currentProjectId: project };
});
