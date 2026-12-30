window.__mockGitDiff = {
  files: [
    {
      path: 'src/copy-test-file.ts', status: 'M', insertions: 1, deletions: 1, binary: false, language: 'typescript',
      original: 'first original line\nsecond original line\nthird original line\n',
      modified: 'first original line\nSECOND MODIFIED LINE\nthird original line\n',
    },
  ],
};
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  const path = '/mock/diffviewer-copy';
  state.projects.push({
    id: 'proj-diffviewer-copy', name: 'DiffViewer Copy Test', path, github_url: null, default_agent: 'claude',
    last_opened: now, created_at: now,
  });
  const laneIds = {};
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    const id = `lane-copy-${lane.name.toLowerCase().replace(/\s+/g, '-')}`;
    laneIds[lane.name] = id;
    state.swimlanes.push({ ...lane, id, position, created_at: now });
  });
  // Without a session that runs, the task opens as a form and has no Changes button.
  state.sessions.push({
    id: 'sess-diffviewer-copy', taskId: 'task-diffviewer-copy', projectId: 'proj-diffviewer-copy', pid: 8888,
    status: 'running', shell: 'bash', cwd: path, startedAt: now, exitCode: null,
  });
  state.tasks.push({
    id: 'task-diffviewer-copy', display_id: 1, title: 'DiffViewer Copy Task',
    description: 'Task used to exercise DiffViewer copy / select-all', swimlane_id: laneIds['Code Review'], position: 0,
    agent: 'claude', session_id: 'sess-diffviewer-copy', worktree_path: '/mock/worktrees/diffviewer-copy',
    branch_name: 'feature/diffviewer-copy', pr_number: null, pr_url: null, base_branch: 'main', archived_at: null,
    created_at: now, updated_at: now,
  });
  return { currentProjectId: 'proj-diffviewer-copy' };
});
