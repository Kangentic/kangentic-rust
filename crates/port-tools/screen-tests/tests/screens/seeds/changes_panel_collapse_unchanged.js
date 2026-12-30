(() => {
  // Two changes far apart, with many lines between them that can be folded.
  const original = ['// big file', 'export const config = {'];
  for (let field = 1; field <= 60; field += 1) original.push(`  field${field}: ${field},`);
  original.push('};', '');
  const modified = [...original];
  modified[11] = '  field10: 10000,';
  modified[51] = '  field50: 50000,';
  window.__mockGitDiff = {
    files: [
      {
        path: 'big.ts', status: 'M', insertions: 2, deletions: 2, original: original.join('\n'),
        modified: modified.join('\n'), language: 'typescript',
      },
      {
        path: 'other.ts', status: 'M', insertions: 1, deletions: 1, original: 'export const x = 1;\n',
        modified: 'export const x = 2;\n', language: 'typescript',
      },
    ],
    totalInsertions: 3,
    totalDeletions: 3,
  };
})();
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  const path = '/mock/collapse-test';
  state.projects.push({
    id: 'proj-collapse', name: 'Collapse Test', path, github_url: null, default_agent: 'claude', last_opened: now,
    created_at: now,
  });
  const laneIds = {};
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    const id = `lane-co-${lane.name.toLowerCase().replace(/\s+/g, '-')}`;
    laneIds[lane.name] = id;
    state.swimlanes.push({ ...lane, id, position, created_at: now });
  });
  state.sessions.push({
    id: 'sess-collapse', taskId: 'task-collapse', projectId: 'proj-collapse', pid: 9999, status: 'running',
    shell: 'bash', cwd: path, startedAt: now, exitCode: null,
  });
  state.tasks.push({
    id: 'task-collapse', title: 'Collapse Task', description: 'Collapse-unchanged toggle test',
    swimlane_id: laneIds['Code Review'], position: 0, agent: 'claude', session_id: 'sess-collapse',
    worktree_path: '/mock/worktrees/collapse', branch_name: 'feature/collapse', pr_number: null, pr_url: null,
    base_branch: 'main', archived_at: null, created_at: now, updated_at: now,
  });
  return { currentProjectId: 'proj-collapse' };
});
