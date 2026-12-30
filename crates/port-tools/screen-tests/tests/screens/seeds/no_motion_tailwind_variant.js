window.__mockGitDiff = {
  files: [
    { path: 'src/a.ts', status: 'M', insertions: 3, deletions: 1, original: 'old a', modified: 'new a', language: 'typescript' },
    { path: 'src/b.ts', status: 'M', insertions: 2, deletions: 0, original: 'old b', modified: 'new b', language: 'typescript' },
  ],
  totalInsertions: 5,
  totalDeletions: 1,
};

window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  const project = 'proj-no-motion';
  const task = 'task-no-motion';
  const session = 'sess-no-motion';
  const path = '/mock/no-motion-test';
  state.projects.push({
    id: project, name: 'No Motion Test', path, github_url: null, default_agent: 'claude', last_opened: now, created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach((template, position) => {
    state.swimlanes.push({ ...template, id: `lane-nm-${position}`, position, created_at: now });
  });
  state.sessions.push({
    id: session, taskId: task, projectId: project, pid: 9999, status: 'running', shell: 'bash', cwd: path, startedAt: now,
    exitCode: null,
  });
  state.tasks.push({
    id: task, title: 'No Motion Task', description: 'Task used for the no-motion Tailwind variant test',
    swimlane_id: state.swimlanes.find((lane) => lane.name === 'Code Review').id, position: 0, agent: 'claude', session_id: session,
    worktree_path: '/mock/worktrees/no-motion', branch_name: 'feature/no-motion', pr_number: null, pr_url: null, base_branch: 'main',
    archived_at: null, created_at: now, updated_at: now,
  });
  return { currentProjectId: project };
});
