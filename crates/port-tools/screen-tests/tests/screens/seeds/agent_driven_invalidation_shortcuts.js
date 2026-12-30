// One shortcut for each project. A test can hold the answer back, to see what shows before it comes.
(() => {
  // A card with no agent opens its edit form, which has no shortcut buttons. Only the card of Alpha is opened.
  window.__mockPreConfigure((state) => {
    for (const task of state.tasks.filter((one) => one.projectId === 'proj-inv-a')) {
      task.swimlane_id = 'inv-lane-2';
      task.session_id = `sess-${task.id}`;
      state.sessions.push({
        id: task.session_id, taskId: task.id, projectId: task.projectId, pid: 3000, status: 'running', shell: 'bash',
        cwd: '/mock', startedAt: task.created_at, exitCode: null,
      });
    }
  });
  const byProject = {
    'proj-inv-a': [{ id: 'sc-alpha', label: 'Alpha Shortcut', command: 'echo alpha', source: 'team' }],
    'proj-inv-b': [{ id: 'sc-beta', label: 'Beta Shortcut', command: 'echo beta', source: 'team' }],
  };
  window.electronAPI.boardConfig.getShortcuts = async () => {
    if (window.__holdShortcuts) {
      await new Promise((resolve) => {
        window.__releaseShortcuts = window.__releaseShortcuts || [];
        window.__releaseShortcuts.push(resolve);
      });
    }
    const project = await window.electronAPI.projects.getCurrent();
    return project ? byProject[project.id] : [];
  };
})();
