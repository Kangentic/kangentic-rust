({ project, otherProjects, columns, tasks, completed, sessions, workflows, links, config, startsAgent, popOut }) => {
  const isTime = (key) => key === 'last_opened' || /(_at|At)$/.test(key);
  const timeOf = (hours) => new Date(Date.now() + hours * 60 * 60 * 1000).toISOString();
  // A number where a time belongs is that many hours from now.
  const read = (given) => Object.fromEntries(Object.entries(given ?? {}).map(([key, value]) => (
    [key, isTime(key) && typeof value === 'number' ? timeOf(value) : value]
  )));
  const now = timeOf(0);

  const asProject = (given, position) => {
    const name = given?.name ?? 'kangentic';
    return {
      id: 'project-one', name, path: `/mock/${name}`, github_url: null, default_agent: 'claude', group_id: null, position,
      last_opened: now, created_at: now, ...read(given),
    };
  };
  const projects = [project, ...otherProjects].map(asProject);
  const home = projects[0];

  const asPlanned = (given) => ({
    description: `${given.title}, planned by the workflow agent.`, project_id: null, existing_task_id: null,
    route_start_swimlane_id: null, route_last_swimlane_id: null, skipped_swimlane_ids: [], labels: [], priority: 0,
    canvas_x: null, canvas_y: null, ...given,
  });
  window.__mockWorkflows = workflows.map(({ projectId, draft, ...given }) => ({
    ...(projectId ? { projectId } : {}),
    workflow: {
      agent_name: 'claude', ...read(given),
      draft: draft ? { links: [], ...draft, tasks: (draft.tasks ?? []).map(asPlanned) } : null,
    },
  }));

  const allTasks = [...tasks, ...completed];
  window.__mockWorkflowLinks = links.map(([blocker, blocked]) => ({
    workflow_id: allTasks.find((task) => task.id === blocked).workflow_id, blocker_task_id: blocker, blocked_task_id: blocked,
  }));

  const allSessions = sessions.map(({ activity, ...given }, place) => ({
    activity,
    row: {
      id: `session-${given.taskId}`, projectId: home.id, pid: 9000 + place, status: 'running', shell: 'bash', cwd: home.path,
      startedAt: now, exitCode: null, resuming: false, ...read(given),
    },
  }));

  const countInLane = {};
  const asTask = (given, place) => {
    const lane = given.swimlane_id ?? 'lane-0';
    const position = countInLane[lane] ?? 0;
    countInLane[lane] = position + 1;
    const workflow = workflows.find((one) => one.id === given.workflow_id);
    return {
      display_id: place + 1, description: '', swimlane_id: lane, position, agent: 'claude',
      session_id: allSessions.find(({ row }) => row.taskId === given.id)?.row.id ?? null, worktree_path: null, branch_name: null,
      pr_number: null, pr_url: null, pr_state: null, base_branch: null, use_worktree: 0, labels: [], priority: 0, attachment_count: 0,
      archived_at: lane === 'lane-6' ? now : null, workflow_id: null,
      workflow_project_id: given.workflow_id ? workflow?.projectId ?? home.id : null, route_start_swimlane_id: null,
      route_last_swimlane_id: null, skipped_swimlane_ids: [], canvas_x: null, canvas_y: null, created_at: now, updated_at: now,
      ...read(given),
    };
  };
  const rows = allTasks.map(asTask);

  window.__mockPreConfigure((state) => {
    if (startsAgent) state.config.workflows = { agent: 'claude', model: 'haiku', effort: null };
    Object.assign(state.config, config);
    state.projects.push(...projects);
    state.DEFAULT_SWIMLANES.forEach((template, position) => {
      state.swimlanes.push({ ...template, id: `lane-${position}`, position, created_at: now, ...columns?.[template.name] });
    });
    state.tasks.push(...rows.slice(0, tasks.length));
    state.archivedTasks.push(...rows.slice(tasks.length));
    for (const { activity, row } of allSessions) {
      state.sessions.push(row);
      if (activity) state.activityCache[row.id] = activity;
    }
    return { currentProjectId: home.id };
  });
  if (popOut) window.electronAPI.popOut.descriptor = popOut;
}
