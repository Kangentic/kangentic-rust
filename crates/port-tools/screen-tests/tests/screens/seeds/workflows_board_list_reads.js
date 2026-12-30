// Counts how often the page asks for the list of all workflows, from the first time on.
(() => {
  const { workflows } = window.electronAPI;
  const listAll = workflows.listAll;
  window.__workflowListReads = 0;
  workflows.listAll = () => {
    window.__workflowListReads += 1;
    return listAll();
  };
})();
