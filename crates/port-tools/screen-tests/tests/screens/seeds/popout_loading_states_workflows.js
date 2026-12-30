window.__mockWorkflows = [{
  projectId: '${PROJECT}',
  workflow: {
    id: 'wf-loading', title: 'Harden the API', state: 'running', color_slot: 3, created_at: new Date().toISOString(),
    started_at: new Date().toISOString(),
  },
}];

(() => {
  // `fail` refuses every read, because the page may ask more than once. `hold` lets each wait until `__releaseWorkflows()`.
  const read = window.electronAPI.workflows.listAll.bind(window.electronAPI.workflows);
  window.__workflowsMode = '${MODE}';
  window.__workflowsHeld = [];
  window.__releaseWorkflows = () => {
    window.__workflowsHeld.splice(0).forEach((release) => release());
  };
  window.electronAPI.workflows.listAll = () => {
    if (window.__workflowsMode === 'fail') return Promise.reject(new Error('every project is busy'));
    if (window.__workflowsMode === 'hold') {
      return new Promise((resolve) => {
        window.__workflowsHeld.push(() => resolve(read()));
      });
    }
    return read();
  };
})();
