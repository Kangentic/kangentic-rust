// Keeps who listens for warnings, so that a test can send one as the core does. The app begins to listen once, as it opens.
window.__warningsPushListeners = [];
window.electronAPI.boardConfig.onWarnings = (listener) => {
  window.__warningsPushListeners.push(listener);
  return () => {
    const place = window.__warningsPushListeners.indexOf(listener);
    if (place >= 0) window.__warningsPushListeners.splice(place, 1);
  };
};
