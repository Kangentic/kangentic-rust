// Notes each save and each open in the order the core would see them. A save takes 300 ms, so an open that did not wait for it would
// be the first in the list.
window.__orderLog = [];
window.__savedBlobs = [];
(() => {
  const { tasks, popOut } = window.electronAPI;
  const originalSave = tasks.setDetailViewState;
  tasks.setDetailViewState = async (taskId, state, projectId) => {
    window.__orderLog.push('save-start');
    window.__savedBlobs.push(state);
    await new Promise((resolve) => setTimeout(resolve, 300));
    await originalSave(taskId, state, projectId);
    window.__orderLog.push('save-end');
  };
  const originalOpen = popOut.open;
  popOut.open = (...args) => {
    window.__orderLog.push('open');
    return originalOpen.apply(popOut, args);
  };
})();
