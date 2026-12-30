// Projects, tasks and sessions of one test, and what a search finds. The first project is the open one.
window.__mockPreConfigure((state) => {
  const setup = ${SETUP};
  const now = new Date().toISOString();

  for (const project of setup.projects) {
    state.projects.push({
      github_url: null, default_agent: 'claude', last_opened: now, created_at: now, ...project,
    });
  }
  state.DEFAULT_SWIMLANES.forEach((lane, index) => {
    state.swimlanes.push({ ...lane, id: `lane-${index}`, position: index, created_at: now });
  });
  for (const task of setup.tasks ?? []) {
    state.tasks.push({
      description: '', swimlane_id: 'lane-0', position: 0, agent: null, session_id: null,
      worktree_path: null, branch_name: null, pr_number: null, pr_url: null, base_branch: null,
      archived_at: null, created_at: now, updated_at: now, ...task,
    });
  }
  for (const session of setup.sessions ?? []) {
    state.sessions.push({
      pid: 9999, status: 'running', shell: 'bash', startedAt: now, exitCode: null, ...session,
    });
  }
  return { currentProjectId: setup.projects[0].id, ...setup.answers };
});
