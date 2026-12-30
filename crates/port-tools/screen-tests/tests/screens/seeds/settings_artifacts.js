// Claude has a permission mode "Plan (Read-Only)", and Codex has none of that name.
window.__mockAgentListOverrides = {
  claude: { designEffort: 'high' },
  codex: { found: true, path: '/usr/bin/codex', version: '1.0.0', capabilities: { supportsModelOverride: true } },
};
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.config.artifacts = { designAgent: { agent: 'claude', model: null, effort: null, permissionMode: 'plan' } };
  state.projects.push({
    id: 'settings-artifacts-proj', name: 'kangentic', path: '/mock/kangentic', github_url: null,
    default_agent: 'claude', group_id: null, position: 0, last_opened: now, created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({ ...lane, id: `lane-${position}`, position, created_at: now });
  });
  return { currentProjectId: 'settings-artifacts-proj' };
});
