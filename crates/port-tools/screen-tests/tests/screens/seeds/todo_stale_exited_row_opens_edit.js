// Three tasks: one back in To Do whose ended session the page still has, one in Planning with an agent that runs, and one in Planning
// that has no session yet.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  const path = '/mock/todo-stale-row-test';
  state.projects.push({
    id: 'project-one', name: 'Todo Stale Row Test', path, github_url: null, default_agent: 'claude', last_opened: now, created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({ ...lane, id: `lane-${position}`, position, created_at: now });
  });
  const addTask = (id, lane, fields) => state.tasks.push({
    id, description: '', swimlane_id: state.swimlanes.find((one) => one.name === lane).id, position: 0, agent: 'claude',
    session_id: null, worktree_path: null, branch_name: null, pr_number: null, pr_url: null, base_branch: 'main', use_worktree: 1,
    labels: [], priority: 0, attachment_count: 0, archived_at: null, created_at: now, updated_at: now, ...fields,
  });
  const addSession = (id, taskId, fields) => state.sessions.push({
    id, taskId, projectId: 'project-one', shell: 'bash', startedAt: now, resuming: false, agentSessionId: `agent-${id}`, ...fields,
  });
  addTask('task-stale', 'To Do', {
    display_id: 76, title: 'Stale Row Task', description: 'Moved back to To Do while its agent was live',
  });
  addSession('session-stale', 'task-stale', { pid: null, status: 'exited', cwd: `${path}/.kangentic/worktrees/stale`, exitCode: 1 });
  addTask('task-live', 'Planning', {
    display_id: 77, title: 'Live Agent Task', description: 'Running in Planning until the drag back to To Do',
    session_id: 'session-live', worktree_path: `${path}/.kangentic/worktrees/live`, branch_name: 'live-agent-task',
  });
  addSession('session-live', 'task-live', { pid: 4242, status: 'running', cwd: `${path}/.kangentic/worktrees/live`, exitCode: null });
  addTask('task-preparing', 'Planning', { display_id: 78, title: 'Preparing Row Task', position: 1 });
  return { currentProjectId: 'project-one' };
});
