window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.projects.push({
    id: 'proj-markdown-document', name: 'Markdown Document Test', path: '/mock/markdown-document-test',
    github_url: null, default_agent: 'claude', last_opened: now, created_at: now,
  });
  const idOf = (lane) => `lane-md-${lane.toLowerCase().replace(/\s+/g, '-')}`;
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({ ...lane, id: idOf(lane.name), position, created_at: now });
  });
  // With a running session the window shows the task's terminal and the Changes button, and no form.
  state.sessions.push({
    id: 'sess-markdown-document', taskId: 'task-markdown-document', projectId: 'proj-markdown-document',
    pid: 8888, status: 'running', shell: 'bash', cwd: '/mock/markdown-document-test', startedAt: now, exitCode: null,
  });
  state.tasks.push({
    id: 'task-markdown-document', display_id: 1, title: 'Markdown Document Task',
    description: 'Task used to exercise the markdown document preview',
    swimlane_id: idOf('Code Review'), position: 0, agent: 'claude', session_id: 'sess-markdown-document',
    worktree_path: '/mock/worktrees/markdown-document', branch_name: 'feature/markdown-document',
    pr_number: null, pr_url: null, base_branch: 'main', archived_at: null, created_at: now, updated_at: now,
  });
  return { currentProjectId: 'proj-markdown-document' };
});
