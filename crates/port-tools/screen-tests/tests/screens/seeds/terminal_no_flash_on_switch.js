// Four projects. The first one is open, and only it has a task with a running agent. Without any agent the panel has no height at all.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  for (const id of ['proj-flash-a', 'proj-flash-b', 'proj-flash-c', 'proj-flash-d']) {
    state.projects.push({
      id, name: `Flash Project ${id}`, path: `/mock/${id}`, github_url: null, default_agent: 'claude',
      last_opened: now, created_at: now,
    });
  }
  state.DEFAULT_SWIMLANES.forEach((lane, index) => {
    const id = `lane-flash-${lane.name.toLowerCase().replace(/\s+/g, '-')}`;
    state.swimlanes.push({ ...lane, id, position: index, created_at: now });
  });
  state.sessions.push({
    id: 'sess-flash-a', taskId: 'task-flash-a', projectId: 'proj-flash-a', pid: 9999, status: 'running', shell: 'bash',
    cwd: '/mock/proj-flash-a', startedAt: now, exitCode: null,
  });
  state.tasks.push({
    id: 'task-flash-a', display_id: 1, title: 'Flash A Task', description: '', swimlane_id: 'lane-flash-executing', position: 0,
    agent: 'claude', session_id: 'sess-flash-a', worktree_path: null, branch_name: null, pr_number: null, pr_url: null,
    base_branch: null, archived_at: null, created_at: now, updated_at: now,
  });
  return { currentProjectId: 'proj-flash-a' };
});

// Opens another project, as a click on its name does.
window.__switchProject = (id) => {
  const { project } = window.__zustandStores;
  const target = project.getState().projects.find((candidate) => candidate.id === id);
  if (!target) throw new Error(`There is no project ${id}`);
  project.setState({ currentProject: target });
};
