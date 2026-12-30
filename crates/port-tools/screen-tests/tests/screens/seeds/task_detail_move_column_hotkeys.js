// The one task is finished, so it is in no column of the board.
window.__mockPreConfigure((state) => {
  const [task] = state.tasks.splice(0);
  state.archivedTasks.push({ ...task, archived_at: task.created_at });
});
