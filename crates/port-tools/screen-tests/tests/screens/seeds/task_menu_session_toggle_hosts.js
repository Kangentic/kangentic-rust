// Puts the task into a workflow of the open project. A task of the other project stays on its own board, and the canvas shows it all the
// same, as the core does for a workflow over two boards.
window.__mockWorkflows = [{
  // Without it the workflow would be at home in whichever project is open.
  projectId: '${PROJECT}',
  workflow: { id: 'wf-session-toggle', title: 'Session toggle', state: '${STATE}', draft: null, color_slot: 5 },
}];
window.__mockPreConfigure((state) => {
  state.tasks.filter((task) => task.id === '${TASK}').forEach((task) => {
    task.workflow_id = 'wf-session-toggle';
    task.workflow_project_id = '${PROJECT}';
  });
});
