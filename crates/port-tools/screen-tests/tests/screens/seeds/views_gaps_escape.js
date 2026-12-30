window.__mockWorkflows = [{
  workflow: {
    id: 'wf-escape', title: 'Escape plan', state: 'draft', color_slot: 1, agent_name: 'claude',
    draft: { tasks: [], links: [] },
  },
}];
window.__mockPreConfigure((state) => {
  state.config.workflows = { agent: 'claude', model: 'haiku', effort: null };
  return {};
});
