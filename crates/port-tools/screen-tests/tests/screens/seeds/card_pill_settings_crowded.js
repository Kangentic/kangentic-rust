// A card with far too much on it. Its paused session gives it a footer.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  const labels = Array.from({ length: 20 }, (_, index) => `label number ${index + 1}`);
  labels[4] = 'one-label-with-no-place-to-break-it-that-is-wider-than-any-column-of-the-board-could-be';
  state.tasks.push({
    id: 'task-crowded', display_id: 2003, title: 'A title that goes on and on '.repeat(12) + 'x'.repeat(300), description: '',
    swimlane_id: state.swimlanes.find((lane) => lane.name === 'Code Review').id, position: 0, agent: 'claude',
    session_id: 'sess-crowded', worktree_path: null, branch_name: null, pr_number: null, pr_url: null, base_branch: null,
    archived_at: null, labels, priority: 3, created_at: now, updated_at: now,
  });
  state.sessions.push({
    id: 'sess-crowded', taskId: 'task-crowded', projectId: 'proj-card-pill-settings', pid: null, status: 'suspended',
    shell: 'bash', cwd: '/mock/card-pill-settings', startedAt: now, exitCode: null, suspendedBy: 'user',
  });
});
