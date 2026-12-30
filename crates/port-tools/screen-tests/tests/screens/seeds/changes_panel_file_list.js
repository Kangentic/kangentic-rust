window.__mockGitDiff = { files: ${FILES} };

window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.projects.push({
    id: 'proj-filelist', name: 'FileList Test', path: '/mock/filelist-test', github_url: null,
    default_agent: 'claude', last_opened: now, created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({ ...lane, id: 'lane-' + position, position, created_at: now });
  });
  state.sessions.push({
    id: 'sess-filelist', taskId: 'task-filelist', projectId: 'proj-filelist', pid: 9999, status: 'running',
    shell: 'bash', cwd: '/mock/filelist-test', startedAt: now, exitCode: null,
  });
  state.tasks.push({
    id: 'task-filelist', title: 'FileList Task', description: 'A task with changed files',
    swimlane_id: state.swimlanes.find((lane) => lane.name === 'Code Review').id, position: 0,
    agent: 'claude', session_id: 'sess-filelist', worktree_path: '/mock/worktrees/filelist',
    branch_name: 'feature/filelist', pr_number: null, pr_url: null, base_branch: 'main',
    archived_at: null, created_at: now, updated_at: now,
  });
  return { currentProjectId: 'proj-filelist' };
});
