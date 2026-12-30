// One task in Executing for each thing an agent can be at, with its running session.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  // Two minutes into each wait, so that a tip has a time to tell.
  const since = Date.now() - 120000;
  state.projects.push({
    id: 'proj-tab-marks', name: 'Tab Marks', path: '/mock/tab-marks', github_url: null, default_agent: 'claude',
    last_opened: now, created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({ ...lane, id: `lane-tab-${position}`, position, created_at: now });
  });
  const executing = state.swimlanes.find((lane) => lane.name === 'Executing');
  [
    { key: 'working', activity: 'thinking', reason: { kind: 'turn-active' } },
    { key: 'question', activity: 'permission', reason: { kind: 'permission', since, waitKind: 'question' } },
    { key: 'approval', activity: 'permission', reason: { kind: 'permission', since, waitKind: 'approval' } },
    { key: 'finished', activity: 'idle', reason: { kind: 'idle', since } },
    { key: 'stopped', activity: 'idle', reason: { kind: 'idle', since, stopped: true } },
    { key: 'isolated', activity: 'thinking', reason: { kind: 'turn-active' }, lane: 'lane-review-isolated' },
    // Nobody has said a reason yet.
    { key: 'bare', activity: 'thinking', reason: undefined },
  ].forEach(({ key, activity, reason, lane }, position) => {
    const session = `sess-tab-${key}`;
    state.sessions.push({
      id: session, taskId: `task-tab-${key}`, projectId: 'proj-tab-marks', pid: 5000 + position, status: 'running',
      shell: 'bash', cwd: '/mock/tab-marks', startedAt: now, exitCode: null, resuming: false, isolatedSwimlaneId: lane ?? null,
    });
    state.activityCache[session] = activity;
    state.activityReasonCache[session] = reason;
    state.tasks.push({
      id: `task-tab-${key}`, display_id: position + 1, title: `tab-${key}`, description: '', swimlane_id: executing.id, position,
      agent: 'claude', model_override: null, effort_override: null, session_id: session, worktree_path: null, branch_name: null,
      pr_number: null, pr_url: null, base_branch: null, labels: [], priority: 0, attachment_count: 0, archived_at: null,
      created_at: now, updated_at: now,
    });
  });
  return { currentProjectId: 'proj-tab-marks' };
});
