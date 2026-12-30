// What the terminal said before is held back until the test lets it go. It is one promise, so all that comes later goes straight through.
window.__mockScrollbackGate = {
  'session-running': new Promise((resolve) => { window.__releaseScrollbackGate = resolve; }),
};
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.projects.push({
    id: 'project-hidden', name: 'Arrival Hidden', path: '/mock/arrival-hidden', github_url: null, default_agent: 'claude',
    last_opened: now, created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach((template, position) => {
    state.swimlanes.push({ ...template, id: `lane-${position}`, position, created_at: now });
  });
  const laneOf = (name) => state.swimlanes.find((lane) => lane.name === name).id;

  state.sessions.push({
    id: 'session-running', taskId: 'task-running', projectId: 'project-hidden', pid: 7300, status: 'running', shell: 'bash',
    cwd: '/mock/arrival-hidden', startedAt: now, exitCode: null, resuming: false,
  });
  const task = {
    description: '', position: 0, worktree_path: null, branch_name: null, pr_number: null, pr_url: null, base_branch: null,
    archived_at: null, created_at: now, updated_at: now,
  };
  state.tasks.push({
    ...task, id: 'task-running', display_id: 1, title: 'Agent in the panel', swimlane_id: laneOf('Executing'), agent: 'claude',
    session_id: 'session-running',
  });
  state.tasks.push({
    ...task, id: 'task-plain', display_id: 2, title: 'Card with a Delete confirm', swimlane_id: laneOf('To Do'), agent: null,
    session_id: null,
  });
  state.activityCache['session-running'] = 'idle';
  return { currentProjectId: 'project-hidden' };
});
