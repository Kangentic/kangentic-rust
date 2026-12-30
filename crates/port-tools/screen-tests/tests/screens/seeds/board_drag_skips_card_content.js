// Six cards with a working agent in Executing, and one card to drag in To Do.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  const projectId = 'proj-card-content';
  const path = '/mock/card-content';
  state.projects.push({
    id: projectId, name: 'Card Content', path, github_url: null, default_agent: 'claude', last_opened: now, created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach(({ name, role, color, icon, is_archived, permission_strategy }, position) => {
    state.swimlanes.push({
      id: `lane-content-${position}`, name, role, color, icon, is_archived, permission_strategy: permission_strategy ?? null,
      auto_spawn: false, position, created_at: now,
    });
  });
  const addTask = (id, title, lane, position, sessionId) => {
    state.tasks.push({
      id, title, description: '', swimlane_id: state.swimlanes.find(({ name }) => name === lane).id, position, agent: 'claude',
      model_override: null, effort_override: null, session_id: sessionId, worktree_path: null, branch_name: null,
      pr_number: null, pr_url: null, base_branch: null, archived_at: null, created_at: now, updated_at: now,
    });
  };
  for (let index = 0; index < 6; index += 1) {
    const id = `sess-card-content-${index}`;
    const taskId = `task-card-content-${index}`;
    state.sessions.push({
      id, taskId, projectId, pid: 9000 + index, status: 'running', shell: 'bash', cwd: path, startedAt: now, exitCode: null,
    });
    state.activityCache[id] = 'thinking';
    addTask(taskId, `Running card ${index}`, 'Executing', index, id);
  }
  addTask('task-card-content-drag', 'Card to drag', 'To Do', 0, null);
  return { currentProjectId: projectId };
});
