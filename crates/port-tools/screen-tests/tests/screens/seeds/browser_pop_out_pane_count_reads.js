// Counts the answers about the task. Without it a test cannot tell a window that waits for something else from one that has not read
// its task yet.
(() => {
  const { monitor } = window.electronAPI;
  const read = monitor.getTaskDetail;
  window.__taskReads = 0;
  monitor.getTaskDetail = async (...asked) => {
    const answer = await read.apply(monitor, asked);
    window.__taskReads += 1;
    return answer;
  };
})();
