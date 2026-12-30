// A second task with an agent of its own, in whose terminal the user types while an agent works in the pane of the first.
window.__mockPreConfigure((state) => {
  const [task] = state.tasks;
  const [session] = state.sessions;
  state.sessions.push({ ...session, id: 'sess-victim', taskId: 'task-victim', pid: 9101 });
  state.tasks.push({ ...task, id: 'task-victim', title: 'Victim Task', session_id: 'sess-victim', position: 1 });
});
