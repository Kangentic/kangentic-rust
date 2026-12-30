(() => {
  window.__mockPreConfigure((state) => {
    state.config.terminal.panelCollapsed = true;
  });
  // Each setting that the app saves from the start.
  window.__configSetCalls = [];
  const { config } = window.electronAPI;
  const { set } = config;
  config.set = (...given) => {
    window.__configSetCalls.push(JSON.parse(JSON.stringify(given[0] || {})));
    return set.apply(config, given);
  };
})();
