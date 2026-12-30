window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.projects.push({
    id: 'proj-handoff-suspend', name: 'Handoff Suspend Test', path: '/mock/handoff-suspend-test',
    github_url: null, default_agent: 'claude', last_opened: now, created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    const id = `lane-${lane.name.toLowerCase().replace(/\s+/g, '-')}`;
    state.swimlanes.push({ ...lane, id, position, created_at: now });
  });
  state.tasks.push({
    id: 'task-handoff-suspend', title: 'Handoff Suspend Probe',
    description: 'Mid-respawn: model change in flight.', swimlane_id: 'lane-executing', position: 0,
    agent: 'claude', session_id: 'session-handoff-suspend',
    worktree_path: '/mock/handoff-suspend-test/.kangentic/worktrees/handoff-suspend',
    branch_name: 'feature/handoff-suspend', pr_number: null, pr_url: null, base_branch: 'main',
    use_worktree: 1, labels: [], priority: 0, attachment_count: 0, archived_at: null,
    created_at: now, updated_at: now,
  });
  state.sessions.push({
    id: 'session-handoff-suspend', taskId: 'task-handoff-suspend', projectId: 'proj-handoff-suspend',
    pid: 4242, status: 'running', shell: 'pwsh', cwd: '/mock/handoff-suspend-test', startedAt: now,
    exitCode: null, resuming: false, agentSessionId: 'agent-handoff-suspend',
  });
  return { currentProjectId: 'proj-handoff-suspend' };
});
