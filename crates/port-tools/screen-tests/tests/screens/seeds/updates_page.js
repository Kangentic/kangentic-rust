// One project with one running task. `COMMAND_TERMINAL` says whether a Command Terminal runs too.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.projects.push({
    id: 'proj-updates-landing', name: 'Landing Project', path: '/mock/landing', github_url: null, default_agent: 'claude',
    last_opened: now, created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({ ...lane, id: `lane-landing-${position}`, position, created_at: now });
  });
  const session = {
    projectId: 'proj-updates-landing', status: 'running', shell: 'bash', cwd: '/mock/landing', startedAt: now, exitCode: null,
    resuming: false,
  };
  state.sessions.push({ ...session, id: 'sess-updates-landing', taskId: 'task-updates-landing', pid: 7301 });
  state.tasks.push({
    id: 'task-updates-landing', display_id: 1, title: 'Landing task', description: '',
    swimlane_id: state.swimlanes.find((lane) => lane.name === 'Executing').id, position: 0, agent: 'claude',
    session_id: 'sess-updates-landing', worktree_path: null, branch_name: null, pr_number: null, pr_url: null, base_branch: null,
    archived_at: null, created_at: now, updated_at: now,
  });
  if (${COMMAND_TERMINAL}) {
    state.sessions.push({
      ...session, id: 'sess-updates-landing-terminal', taskId: 'tag-landing-terminal', pid: 7302, transient: true,
      commandTerminalSlot: 'slot-1', commandTerminalBranch: 'main',
    });
  }
  const searchHits = [{
    kind: 'conversation', projectId: 'proj-updates-landing', projectName: 'Landing Project', taskId: 'task-updates-landing',
    taskTitle: 'Landing task', sessionId: 'sess-landing-conversation', agentName: 'Claude Code', chunkId: 1,
    turnUuid: 'turn-landing-1', turnKind: 'assistant', turnTs: Date.now(), score: 0.95, matchKind: 'lexical',
    snippet: 'We reworked the auth flow', matchStart: 15, matchEnd: 19, sessionActive: false,
  }];
  return { currentProjectId: 'proj-updates-landing', searchHits };
});
