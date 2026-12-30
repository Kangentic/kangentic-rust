// The second project has a shortcut with an icon outside the usual few, and a card with a running agent, whose window shows it.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  const projectId = 'proj-icons-b';
  const lane = state.swimlanes.find((one) => one.projectId === projectId && one.name === 'Code Review');
  state.sessions.push({
    id: 'sess-icons-shortcut', taskId: 'task-icons-shortcut', projectId, pid: 9999, status: 'running', shell: 'bash',
    cwd: '/mock/projects/proj-icons-b', startedAt: now, exitCode: null,
  });
  state.tasks.push({
    id: 'task-icons-shortcut', projectId, display_id: 1, title: 'Plan the launch', description: '', swimlane_id: lane.id, position: 0,
    agent: 'claude', session_id: 'sess-icons-shortcut', worktree_path: '/mock/worktrees/icons-shortcut',
    branch_name: 'feature/icons-shortcut', pr_number: null, pr_url: null, base_branch: 'main', archived_at: null,
    created_at: now, updated_at: now,
  });
});
window.electronAPI.boardConfig.getShortcuts = async () => {
  const current = await window.electronAPI.projects.getCurrent();
  if (current?.id !== 'proj-icons-b') return [];
  return [{ id: 'shortcut-launch', label: 'Launch Pad', icon: 'rocket', command: 'echo launch', source: 'team' }];
};
