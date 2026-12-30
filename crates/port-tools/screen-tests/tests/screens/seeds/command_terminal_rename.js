// Holds the first start of a terminal until the test lets it go. Until then the terminal has no session.
(() => {
  const start = window.electronAPI.sessions.spawnTransient;
  window.electronAPI.sessions.spawnTransient = (input) => new Promise((resolve, reject) => {
    window.__releaseTerminalStart = () => { start(input).then(resolve, reject); };
  });
})();
