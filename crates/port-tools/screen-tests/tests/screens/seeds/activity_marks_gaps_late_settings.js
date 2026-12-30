// The Agent Monitor in a window of its own, with animations off. The settings come only after `__releaseConfig`.
(() => {
  window.__mockPreConfigure((state) => {
    state.config.animationsEnabled = false;
    return {};
  });
  window.electronAPI.popOut.descriptor = { kind: 'monitor', params: {} };
  const gate = new Promise((resolve) => { window.__releaseConfig = resolve; });
  const { config } = window.electronAPI;
  ['get', 'getGlobal'].forEach((name) => {
    const original = config[name];
    config[name] = (...given) => {
      window.__configAsked = true;
      return gate.then(() => original.apply(config, given));
    };
  });
})();
