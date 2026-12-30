(() => {
  const hoursAgo = (hours) => new Date(Date.now() - hours * 60 * 60 * 1000).toISOString();
  window.__mockWorkflows = [
    { workflow: {
      id: 'wf-usage', title: 'Usage budgets', state: 'running', draft: null, color_slot: 5,
      agent_name: 'claude', started_at: hoursAgo(5),
    } },
    { workflow: {
      id: 'wf-paused', title: 'Paused rollout', state: 'paused', draft: null, color_slot: 3,
      agent_name: 'claude', started_at: hoursAgo(5), paused_at: hoursAgo(2.5),
    } },
  ];
  window.__mockWorkflowLinks = [];
  window.__mockPreConfigure((state) => {
    const now = new Date().toISOString();
    state.config.sidebar = { width: 240 };
    state.config.sidebarVisible = true;
    state.config.workflows = { agent: 'claude', model: 'haiku', effort: null };
    state.projects.push({
      id: 'workflows-reconcile-proj', name: 'kangentic', path: '/mock/kangentic', github_url: null,
      default_agent: 'claude', group_id: null, position: 0, last_opened: now, created_at: now,
    });
    state.DEFAULT_SWIMLANES.forEach((lane, position) => {
      state.swimlanes.push({ ...lane, id: `lane-${position}`, position, created_at: now });
    });
    return { currentProjectId: 'workflows-reconcile-proj' };
  });
})();
