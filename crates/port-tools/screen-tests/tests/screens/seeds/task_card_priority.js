// A task with a priority and labels, one with a label alone, two whose agents have said something, and a finished one.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.config.showTaskNumbers = true;
  state.projects.push({
    id: '${PROJECT}', name: 'Card Priority Test', path: '/mock/card-priority-test', github_url: null, default_agent: 'claude',
    last_opened: now, created_at: now,
  });
  const lanes = {};
  state.DEFAULT_SWIMLANES.forEach((template, position) => {
    lanes[template.name] = `lane-priority-${position}`;
    state.swimlanes.push({ ...template, id: lanes[template.name], position, created_at: now });
  });
  const task = (lane, fields) => ({
    swimlane_id: lanes[lane], position: 0, description: '', agent: null, session_id: null, worktree_path: null, branch_name: null,
    pr_number: null, pr_url: null, base_branch: null, archived_at: null, labels: [], priority: 0, created_at: now, updated_at: now,
    ...fields,
  });
  const running = (fields, pid) => {
    const session = `session-${fields.id}`;
    state.sessions.push({
      id: session, taskId: fields.id, projectId: '${PROJECT}', pid, status: 'running', shell: 'bash', cwd: '/mock/card-priority-test',
      startedAt: now, exitCode: null, resuming: false, agentSessionId: `agent-${fields.id}`,
    });
    state.activityCache[session] = 'thinking';
    state.messageTrailCache[session] = [{ uuid: `t-${fields.id}`, ts: 1, text: 'The tap works.' }];
    state.tasks.push(task('Executing', { agent: 'claude', session_id: session, ...fields }));
  };

  state.tasks.push(task('To Do', {
    id: '${LABELLED}', display_id: 1048, title: '${LABELLED_TITLE}', priority: 3, labels: ['ui', 'git'],
  }));
  state.tasks.push(task('To Do', {
    id: '${PLAIN}', display_id: 1050, title: '${PLAIN_TITLE}', position: 1, labels: ['refactor'],
  }));
  running({ id: '${TRAIL}', display_id: 1040, title: 'Install channels', priority: 2 }, 9001);
  running({ id: '${LABELLED_TRAIL}', display_id: 1041, title: 'Retry a timed-out check', position: 1, labels: ['ci'] }, 9002);
  state.archivedTasks.push(task('Done', {
    id: '${DONE}', display_id: 1035, title: 'Base a task on a tag', priority: 4, labels: ['git'], archived_at: now,
  }));
  return { currentProjectId: '${PROJECT}' };
});
