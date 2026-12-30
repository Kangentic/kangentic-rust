window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.projects.push({
    id: 'proj-workflow-complete', name: 'Workflow Complete Test', path: '/mock/workflow-complete-test', github_url: null,
    default_agent: 'claude', last_opened: now, created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({ ...lane, id: `lane-workflow-complete-${position}`, position, created_at: now });
  });
  return { currentProjectId: 'proj-workflow-complete' };
});
