(() => {
  const read = window.electronAPI.git.fileContent;
  window.__failFileContentReads = true;
  window.electronAPI.git.fileContent = (request) => (window.__failFileContentReads
    ? Promise.reject(new Error('read-failed: worktree unavailable'))
    : read(request));
})();
