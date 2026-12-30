// A project that is not open yet, with three tasks in Merge: one has a running agent and two wait. Who waits for what is worked out by
// the core, so a test hands over the line itself. SETUP has it and what a case wants to be different:
// line: the line as the core sends it. rows: those of the Agent Monitor. task: other fields of "Fix login redirect".
// project: other fields of the project. agents: other settings of the agents. hasDocs: a second project with one waiting task.
(() => {
  const setup = ${SETUP};
  window.__mockQueueSnapshot = setup.line;
  if (setup.rows) window.__mockMonitorRows = setup.rows;
  window.__mockPreConfigure((state) => {
    const now = new Date().toISOString();
    const dates = { last_opened: now, created_at: now };
    state.projects.push({
      id: 'proj-limit', name: 'Sample app', path: '/mock/sample-app', github_url: null, default_agent: 'claude', ...dates,
      ...setup.project,
    });
    state.DEFAULT_SWIMLANES.forEach((lane, position) => {
      const id = 'lane-' + lane.name.toLowerCase().replace(/\s+/g, '-');
      state.swimlanes.push({ ...lane, id, position, created_at: now });
    });
    const add = (projectId, cwd, id, displayId, title, status, position, fields) => {
      state.sessions.push({
        id: 'sess-' + id, taskId: 'task-' + id, projectId, pid: null, status, shell: 'bash', cwd, startedAt: now, exitCode: null,
      });
      state.tasks.push({
        id: 'task-' + id, display_id: displayId, title, description: 'Details of ' + title, swimlane_id: 'lane-merge', position,
        agent: 'claude', session_id: 'sess-' + id, worktree_path: '/mock/wt/' + id, branch_name: 'feature/' + id,
        pr_number: null, pr_url: null, base_branch: 'main', archived_at: null, created_at: now, updated_at: now, ...fields,
      });
    };
    add('proj-limit', '/mock/sample-app', 'running', 412, 'Migrate settings', 'running', 0);
    add('proj-limit', '/mock/sample-app', 'second', 420, 'Add CSV export', 'queued', 1);
    add('proj-limit', '/mock/sample-app', 'third', 421, 'Fix login redirect', 'queued', 2, setup.task);
    if (setup.agents) Object.assign(state.config.agent, setup.agents);
    if (setup.hasDocs) {
      state.projects.push({
        id: 'proj-docs', name: 'Docs site', path: '/mock/docs-site', github_url: null, default_agent: 'claude',
        default_model: null, default_effort: null, ...dates,
      });
      add('proj-docs', '/mock/docs-site', 'remote', 430, 'Audit docs', 'queued', 3);
    }
  });
})();
