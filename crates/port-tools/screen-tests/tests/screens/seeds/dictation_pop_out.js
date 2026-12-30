// One project with a task whose agent runs and whose Browser pane has a page, and a Command Terminal in the first slot.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  const project = 'proj-popout-dictation';
  const path = '/mock/popout-dictation';
  state.projects.push({
    id: project, name: 'Pop-out Dictation Test', path, github_url: null, default_agent: 'claude', last_opened: now, created_at: now,
  });
  state.projectConfigs[path] = { browser: { enabled: true } };
  state.DEFAULT_SWIMLANES.forEach((template, position) => {
    state.swimlanes.push({ ...template, id: `lane-popout-dictation-${position}`, position, created_at: now });
  });
  const running = { projectId: project, status: 'running', shell: 'bash', cwd: path, startedAt: now, exitCode: null };
  state.sessions.push({ ...running, id: 'sess-popout-dictation', taskId: 'task-popout-dictation', pid: 9401 });
  state.sessions.push({
    ...running, id: 'sess-popout-dictation-terminal', taskId: 'sess-popout-dictation-terminal', pid: 9402, resuming: false,
    transient: true, commandTerminalSlot: 'slot-1', commandTerminalBranch: 'main', commandTerminalLabel: null,
  });
  state.tasks.push({
    id: 'task-popout-dictation', projectId: project, title: 'Pop-out Dictation Task', description: '',
    swimlane_id: state.swimlanes.find((lane) => lane.name === 'Code Review').id, position: 0, agent: 'claude',
    session_id: 'sess-popout-dictation', worktree_path: null, branch_name: null, pr_number: null, pr_url: null, base_branch: 'main',
    archived_at: null, created_at: now, updated_at: now,
  });
  return { currentProjectId: project };
});
window.__mockBrowser.seedTaskUrl('task-popout-dictation', 'http://localhost:5173/');
