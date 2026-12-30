window.__mockPreConfigure(function (state) {
  var seededAt = new Date().toISOString();
  state.config.displayLanguage = 'ru';
  state.config.hasAnsweredLanguageSuggestion = true;
  state.projects.push({
    id: 'proj-notices', name: 'Notices', path: '/mock/notices', github_url: null, default_agent: 'claude',
    last_opened: seededAt, created_at: seededAt,
  });
  state.DEFAULT_SWIMLANES.forEach(function (lane, index) {
    state.swimlanes.push(Object.assign({}, lane, { id: 'lane-' + index, position: index, created_at: seededAt }));
  });
  return { currentProjectId: 'proj-notices' };
});
