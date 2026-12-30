// A task whose agent runs and has said nothing yet, one without an agent, one with a paused agent and a finished one. The last two
// still have what their agent said.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.projects.push({
    id: 'proj-agent-trail', name: 'Agent Trail Test', path: '/mock/agent-trail-test', github_url: null, default_agent: 'claude',
    last_opened: now, created_at: now,
  });
  const lanes = {};
  state.DEFAULT_SWIMLANES.forEach((template, position) => {
    lanes[template.name] = `lane-trail-${position}`;
    state.swimlanes.push({ ...template, id: lanes[template.name], position, created_at: now });
  });
  const task = (id, lane, fields) => ({
    id, swimlane_id: lanes[lane], position: 0, agent: 'claude', session_id: `session-${id}`, worktree_path: null, branch_name: null,
    pr_number: null, pr_url: null, base_branch: null, archived_at: null, created_at: now, updated_at: now, ...fields,
  });
  const session = (id, status, fields) => state.sessions.push({
    id: `session-${id}`, taskId: id, projectId: 'proj-agent-trail', pid: null, status, shell: 'bash', cwd: '/mock/agent-trail-test',
    startedAt: now, exitCode: null, resuming: false, agentSessionId: `agent-${id}`, ...fields,
  });
  const said = (id, ...texts) => {
    state.messageTrailCache[`session-${id}`] = texts.map((text, place) => ({ uuid: `${id}-${place}`, ts: place + 1, text }));
  };

  session('${RUNNING}', 'running', { pid: 9999 });
  state.activityCache['session-${RUNNING}'] = 'thinking';
  state.tasks.push(task('${RUNNING}', 'Executing', {
    display_id: 626, title: 'Spike: static demo build of the landing page', description: '${RUNNING_DESCRIPTION}',
  }));
  state.tasks.push(task('${IDLE}', 'To Do', {
    display_id: 631, title: 'Board Manager UI for transition actions', description: '${IDLE_DESCRIPTION}', agent: null,
    session_id: null,
  }));
  session('${PAUSED}', 'suspended');
  said('${PAUSED}', 'Pulled the edge list out of the index.', '${PAUSED_LINE}');
  state.tasks.push(task('${PAUSED}', 'Executing', {
    display_id: 529, title: 'Memory graph: a visual node view', description: '${PAUSED_DESCRIPTION}', position: 1,
  }));
  session('${DONE}', 'exited', { exitCode: 0 });
  said('${DONE}', 'Reading the Changes panel base badge code.', '${DONE_LINE}');
  state.archivedTasks.push(task('${DONE}', 'Done', {
    display_id: 612, title: 'Changes panel: stale base badge after a fetch',
    description: 'The base badge does not re-measure after a fetch.', archived_at: now,
  }));
  return { currentProjectId: 'proj-agent-trail' };
});
