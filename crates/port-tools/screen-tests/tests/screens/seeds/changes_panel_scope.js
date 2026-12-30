// Each scope has another set of files, so that a list says which one it is.
window.__mockGitDiffByScope = {
  branch: { files: [
    { path: 'src/branch-only.ts', status: 'A', insertions: 9, deletions: 0, original: '', modified: 'branch', language: 'typescript' },
    { path: 'src/shared.ts', status: 'M', insertions: 2, deletions: 1, original: 'old', modified: 'new', language: 'typescript' },
  ] },
  working: { files: [
    { path: 'src/shared.ts', status: 'M', insertions: 2, deletions: 1, original: 'old', modified: 'new', language: 'typescript' },
  ] },
  staged: { files: [
    { path: 'src/staged-only.ts', status: 'M', insertions: 4, deletions: 0, original: 'a', modified: 'b', language: 'typescript' },
  ] },
};

window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.projects.push({
    id: 'proj-scope', name: 'Scope Test', path: '/mock/scope-test', github_url: null,
    default_agent: 'claude', last_opened: now, created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({ ...lane, id: `lane-${position}`, position, created_at: now });
  });
  state.sessions.push({
    id: 'sess-scope', taskId: 'task-scope', projectId: 'proj-scope', pid: 9999, status: 'running',
    shell: 'bash', cwd: '/mock/scope-test', startedAt: now, exitCode: null,
  });
  state.tasks.push({
    id: 'task-scope', title: 'Scope Task', description: 'A task with staged and other changes',
    swimlane_id: state.swimlanes.find((lane) => lane.name === 'Code Review').id, position: 0,
    agent: 'claude', session_id: 'sess-scope', worktree_path: '/mock/worktrees/scope',
    branch_name: 'feature/scope', pr_number: null, pr_url: null, base_branch: 'main',
    archived_at: null, created_at: now, updated_at: now,
  });
  return { currentProjectId: 'proj-scope' };
});
