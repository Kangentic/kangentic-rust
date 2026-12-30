// The language of the session, as the core tells it. The project panel is as wide as it can be.
window.__mockShippedLocales = ['en', '${LOCALE}'];
window.__mockPreConfigure(function (state) {
  state.config.displayLanguage = '${LOCALE}';
  state.config.hasAnsweredLanguageSuggestion = true;
  state.config.sidebar = { width: 400 };
  return {};
});
