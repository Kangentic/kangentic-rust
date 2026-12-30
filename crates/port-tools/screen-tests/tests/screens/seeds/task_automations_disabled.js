// One open project with the tasks of a test. A task's `lane` is the name of its column, and `session` the state of its agent.
// `monitored` puts the first task into the Agent Monitor, as one of the `open` project or of an `other` one that no board shows.
{
  const seed = ${SEED};
  const now = new Date().toISOString();
  const project = (id, name, path, position) => ({
    id, name, path, github_url: null, default_agent: 'claude', group_id: null, position, last_opened: now, created_at: now,
  });
  const open = project('proj-automations-disabled', 'Automations Disabled Test', '/mock/automations-disabled', 0);
  const other = project('proj-automations-monitor-other', 'Monitor Other', '/mock/automations-monitor-other', 1);

  const workflows = seed.workflows ?? [];
  window.__mockWorkflows = workflows.map((fields) => ({
    workflow: { state: 'running', draft: null, color_slot: 5, source_task_id: null, ...fields },
  }));
  window.__mockWorkflowLinks = [];

  const monitorRow = (owner, fields) => ({
    projectId: owner.id, projectName: owner.name, outputPeek: [], columnName: 'Executing', commandTerminalBranch: null,
    priority: 0, labels: [], prUrl: null, prNumber: null, prState: null, agentName: 'claude', modelDisplayName: 'Opus 5',
    effort: 'medium', permissionMode: 'auto', startedAt: '2026-01-01T00:00:00.000Z', exitedAt: null, status: 'running',
    activity: 'thinking', activityReason: null, lastEvent: null, contextPercent: null, isolated: false, isCommandTerminal: false,
    workflow: null, track: null, modelReported: true, browserRunning: false, automationsDisabled: false, ...fields,
  });
  if (seed.monitored) {
    const [task] = seed.tasks;
    const [workflow] = workflows;
    window.__mockMonitorRows = [monitorRow(seed.monitored === 'other' ? other : open, {
      sessionId: 'sess-ad-monitor', taskId: task.id, taskTitle: task.title, displayId: task.display_id, columnName: 'To Do',
      workflow: workflow ? { id: workflow.id, title: workflow.title, colorSlot: 5 } : null,
    })];
  } else if (seed.rows) {
    window.__mockMonitorRows = seed.rows.map((fields) => monitorRow(open, fields));
  }

  window.__mockPreConfigure((state) => {
    state.projects.push(open);
    if (seed.monitored === 'other') state.projects.push(other);
    const lanes = {};
    state.DEFAULT_SWIMLANES.forEach((lane, position) => {
      const id = `lane-ad-${position}`;
      lanes[lane.name] = { id, count: 0 };
      state.swimlanes.push({ ...lane, id, position, created_at: now });
    });
    seed.tasks.forEach(({ lane, session, worktree, archived, ...fields }, index) => {
      const sessionId = session ? `session-${fields.id}` : null;
      const column = lanes[lane];
      (archived ? state.archivedTasks : state.tasks).push({
        description: '', swimlane_id: column.id, position: column.count, agent: session ? 'claude' : null, session_id: sessionId,
        worktree_path: worktree ? `${open.path}/.kangentic/worktrees/${fields.id}` : null,
        branch_name: worktree ? `feature/${fields.id}` : null, base_branch: worktree ? 'main' : null, use_worktree: worktree ? 1 : 0,
        pr_number: null, pr_url: null, pr_state: null, labels: [], priority: 0, attachment_count: 0,
        archived_at: archived ? now : null, automations_disabled: false, workflow_id: null,
        workflow_project_id: fields.workflow_id ? open.id : null, route_start_swimlane_id: null, route_last_swimlane_id: null,
        skipped_swimlane_ids: [], canvas_x: null, canvas_y: null, created_at: now, updated_at: now, ...fields,
      });
      column.count += 1;
      if (!session) return;
      const isRunning = session === 'running';
      state.sessions.push({
        id: sessionId, taskId: fields.id, projectId: open.id, pid: isRunning ? 9000 + index : null, status: session,
        shell: 'bash', cwd: open.path, startedAt: now, exitCode: null, resuming: false, agentSessionId: `agent-${fields.id}`,
      });
      if (isRunning) state.activityCache[sessionId] = 'thinking';
    });
    // What an agent said, by the id of its task. The core keeps it when the agent is paused.
    for (const [task, trail] of Object.entries(seed.trails ?? {})) state.messageTrailCache[`session-${task}`] = trail;
    return { currentProjectId: open.id };
  });
}
