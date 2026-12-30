window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  const path = '/mock/archived-no-resume-test';
  state.projects.push({
    id: 'proj-archived-no-resume', name: 'Archived No Resume Test', path,
    github_url: null, default_agent: 'claude', last_opened: now, created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    const id = `lane-${lane.name.toLowerCase().replace(/\s+/g, '-')}`;
    state.swimlanes.push({ ...lane, id, position, created_at: now });
  });
  const task = (fields) => ({
    description: 'Fixture task', position: 0, agent: 'claude', session_id: null, worktree_path: null,
    branch_name: 'feature/archived-no-resume', pr_number: null, pr_url: null, base_branch: 'main',
    use_worktree: 1, labels: [], priority: 0, attachment_count: 0, archived_at: null,
    created_at: now, updated_at: now, ...fields,
  });
  const suspended = (id, taskId, agentSessionId) => ({
    id, taskId, agentSessionId, projectId: 'proj-archived-no-resume', pid: 4242, status: 'suspended',
    shell: 'bash', cwd: path, startedAt: now, exitCode: null, resuming: false,
  });
  // What a move to Done leaves: the task is archived and has neither a worktree nor a session of its own, and the record of its
  // session stays, so that a move back can go on with it.
  state.archivedTasks.push(task({
    id: 'task-archived-no-resume', title: 'Completed Release Probe', swimlane_id: 'lane-done', archived_at: now,
  }));
  state.sessions.push(suspended('session-archived-no-resume', 'task-archived-no-resume', 'agent-session-archived'));
  // The same session in an ordinary column.
  state.tasks.push(task({
    id: 'task-suspended-control', title: 'Suspended Control Probe', swimlane_id: 'lane-executing',
    worktree_path: `${path}/.kangentic/worktrees/control`,
  }));
  state.sessions.push(suspended('session-suspended-control', 'task-suspended-control', 'agent-session-control'));
  return { currentProjectId: 'proj-archived-no-resume' };
});
