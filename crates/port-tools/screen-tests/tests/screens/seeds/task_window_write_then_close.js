// Puts the one task into a window of its own. The core keeps a finished task in the archive, and the seed before this one does not.
window.__mockPreConfigure((state) => {
  if (state.tasks[0].archived_at) state.archivedTasks.push(...state.tasks.splice(0));
});
window.electronAPI.popOut.descriptor = { kind: 'task-detail', params: ${PARAMS} };
