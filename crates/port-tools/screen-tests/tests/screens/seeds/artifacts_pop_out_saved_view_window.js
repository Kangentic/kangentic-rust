// Makes the page the window of its own that a task was moved into. It is told of no artifact.
window.electronAPI.popOut.descriptor = {
  kind: 'task-detail',
  params: {
    taskId: 'task-pop', projectId: 'proj-artifacts-popout-save', taskDisplayId: 1, taskTitle: 'Pop out task',
  },
};
