// Two projects. The first has 20 cards in Done, the newest first, and some of them have labels.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  for (const name of ['alpha', 'beta']) {
    state.projects.push({
      id: 'proj-' + name, name: 'Project ' + name, path: '/mock/' + name, github_url: null, default_agent: 'claude',
      last_opened: now, created_at: now,
    });
  }
  state.DEFAULT_SWIMLANES.forEach((template, position) => {
    state.swimlanes.push({ ...template, id: 'lane-' + position, position, created_at: now });
  });
  const done = state.swimlanes.find((lane) => lane.name === 'Done');
  // By the place of the card.
  const labels = ${LABELS};
  for (let index = 0; index < 20; index += 1) {
    state.archivedTasks.push({
      id: 'done-' + index, projectId: 'proj-alpha', title: 'Done card ' + index, description: '', swimlane_id: done.id,
      position: 0, agent: 'claude', session_id: null, worktree_path: null, branch_name: null, pr_number: null, pr_url: null,
      base_branch: 'main', use_worktree: 0, labels: labels[index] ?? [], priority: 0, attachment_count: 0,
      archived_at: new Date(Date.now() - index * 1000).toISOString(), created_at: now, updated_at: now,
    });
  }
  return { currentProjectId: 'proj-alpha' };
});
