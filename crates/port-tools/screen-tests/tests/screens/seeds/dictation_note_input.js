window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  const isInWorkflow = ${IN_WORKFLOW};
  state.projects.push({
    id: 'project-one', name: 'Dictation', path: '/mock/dictation', github_url: null, default_agent: 'claude',
    last_opened: now, created_at: now,
  });
  state.projectConfigs['/mock/dictation'] = { browser: { enabled: true } };
  state.DEFAULT_SWIMLANES.forEach((template, position) => {
    state.swimlanes.push({ ...template, id: `lane-${position}`, position, created_at: now });
  });
  state.sessions.push({
    id: 'session-one', taskId: 'task-one', projectId: 'project-one', pid: 9300, status: 'running', shell: 'bash',
    cwd: '/mock/dictation', startedAt: now, exitCode: null,
  });
  const task = {
    id: 'task-one', title: 'Dictation task', description: 'It has an agent and a browser',
    swimlane_id: state.swimlanes.find((lane) => lane.name === 'Code Review').id, position: 0, agent: 'claude',
    session_id: 'session-one', worktree_path: null, branch_name: null, pr_number: null, pr_url: null, base_branch: 'main',
    archived_at: null, created_at: now, updated_at: now,
  };
  if (isInWorkflow) {
    task.workflow_id = 'workflow-one';
    task.workflow_project_id = 'project-one';
    // It names no agent, so nothing starts when it opens.
    window.__mockWorkflows = [{
      workflow: { id: 'workflow-one', title: 'Dictation plan', state: 'running', draft: null, color_slot: 1, agent_name: null },
    }];
  }
  state.tasks.push(task);
  return { currentProjectId: 'project-one' };
});
