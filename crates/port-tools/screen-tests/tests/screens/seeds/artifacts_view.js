window.__mockLocalArtifacts = ${ARTIFACTS};
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.projects.push({
    id: 'proj-artifacts-view', name: 'Artifacts View', path: '/mock/artifacts-view', github_url: null,
    default_agent: 'claude', last_opened: now, created_at: now,
  });
  const laneId = (name) => 'lane-' + name.toLowerCase().replace(/\s+/g, '-');
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({ ...lane, id: laneId(lane.name), position, created_at: now });
  });
  state.sessions.push({
    id: 'sess-art', taskId: 'task-art', projectId: 'proj-artifacts-view', pid: 9100, status: 'running',
    shell: 'bash', cwd: '/mock/artifacts-view', startedAt: now, exitCode: null,
  });
  const task = {
    description: '', position: 0, worktree_path: null, branch_name: null, base_branch: 'main', archived_at: null,
    created_at: now, updated_at: now, pr_number: null, pr_url: null, artifacts: [],
  };
  state.tasks.push({
    ...task, id: 'task-art', display_id: 1, title: 'Artifacts task', swimlane_id: laneId('Planning'),
    agent: 'claude', session_id: 'sess-art',
  });
  // Still in To Do, so its window opens on the form.
  state.tasks.push({
    ...task, id: 'task-todo', display_id: 2, title: 'Unstarted task', swimlane_id: laneId('To Do'),
    agent: null, session_id: null, ...${TODO_PATCH},
  });
  return { currentProjectId: 'proj-artifacts-view' };
});
