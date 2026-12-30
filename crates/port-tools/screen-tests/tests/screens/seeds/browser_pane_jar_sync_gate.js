// The project has an address, so the pane goes straight to its page. Before that it asks the core for the task's cookies, and this
// keeps each question. The answer comes when a test calls `__jarSyncResolve`.
(() => {
  window.__mockPreConfigure((state) => {
    state.projectConfigs['/mock/browser-pane'].browser.defaultUrl = 'http://localhost:5173/';
  });
  window.__jarSyncCalls = [];
  const { browser } = window.electronAPI;
  // An older core has no such question.
  if (${IS_MISSING}) {
    delete browser.ensureJar;
    return;
  }
  browser.ensureJar = (taskId, projectId) => {
    window.__jarSyncCalls.push({ taskId, projectId });
    return new Promise((resolve) => { window.__jarSyncResolve = resolve; });
  };
})();
