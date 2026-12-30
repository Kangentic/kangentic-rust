// The second project has a running agent too, so only the wait for its window can keep the panel shut there. The app reads the backlog of a
// project before it opens its windows, and gets no answer while `window.__heldBacklog` waits.
(() => {
  window.__mockPreConfigure((state) => {
    const now = new Date().toISOString();
    state.sessions.push({
      id: 'sess-flash-b', taskId: 'task-flash-b', projectId: 'proj-flash-b', pid: 9998, status: 'running', shell: 'bash',
      cwd: '/mock/proj-flash-b', startedAt: now, exitCode: null,
    });
    state.tasks.push({
      id: 'task-flash-b', display_id: 2, title: 'Flash B Task', description: '', swimlane_id: 'lane-flash-executing', position: 1,
      agent: 'claude', session_id: 'sess-flash-b', worktree_path: null, branch_name: null, pr_number: null, pr_url: null,
      base_branch: null, archived_at: null, created_at: now, updated_at: now,
    });
    return { currentProjectId: 'proj-flash-a' };
  });
  const { backlog } = window.electronAPI;
  const originalList = backlog.list;
  backlog.list = async function (...given) {
    if (window.__heldBacklog) await window.__heldBacklog;
    return originalList.apply(this, given);
  };
})();
