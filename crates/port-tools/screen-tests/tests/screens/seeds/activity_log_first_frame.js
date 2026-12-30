window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  const project = 'proj-activity-first-frame';
  const session = 'sess-activity-first-frame';
  const task = 'task-activity-first-frame';
  const planning = 'lane-planning-activity-first-frame';
  const path = '/mock/activity-first-frame';
  state.projects.push({
    id: project, name: 'Activity First Frame Test', path, github_url: null, default_agent: 'claude', position: 0,
    last_opened: now, created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({
      id: lane.name === 'Planning' ? planning : state.uuid(), name: lane.name, role: lane.role, color: lane.color, icon: lane.icon,
      is_archived: lane.is_archived, is_ghost: lane.is_ghost, permission_mode: lane.permission_mode ?? null,
      auto_spawn: lane.auto_spawn ?? false, auto_command: lane.auto_command ?? null,
      plan_exit_target_id: lane.plan_exit_target_id ?? null, agent_override: lane.agent_override ?? null,
      handoff_context: lane.handoff_context ?? false, position, created_at: now,
    });
  });
  state.sessions.push({
    id: session, taskId: task, projectId: project, pid: 34568, status: 'running', shell: 'bash', cwd: path, startedAt: now,
    exitCode: null, resuming: false, transient: false,
  });
  state.activityCache[session] = 'thinking';
  const count = 300;
  const start = Date.now() - count * 1000;
  state.eventCache[session] = Array.from({ length: count }, (_, index) => (
    { ts: start + index * 1000, type: 'turn_retrying', detail: `evt-${index}` }
  ));
  state.tasks.push({
    id: task, display_id: 9, title: 'Activity First Frame Task', description: 'A task with many activity events',
    swimlane_id: planning, position: 0, agent: 'claude', session_id: session, worktree_path: null, branch_name: null,
    pr_number: null, pr_url: null, base_branch: null, use_worktree: null, labels: [], priority: 0, attachment_count: 0,
    archived_at: null, created_at: now, updated_at: now,
  });
  return { currentProjectId: project };
});
