// Nothing differs in the work tree.
window.__mockGitDiff = { files: [], totalInsertions: 0, totalDeletions: 0 };

window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  const projectId = 'proj-stale-selection';
  const folder = '/mock/stale-selection-test';
  state.projects.push({
    id: projectId, name: 'Stale Selection Test', path: folder, github_url: null, default_agent: 'claude',
    last_opened: now, created_at: now,
  });
  const laneIds = {};
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    const id = `lane-ss-${position}`;
    laneIds[lane.name] = id;
    state.swimlanes.push({ ...lane, id, position, created_at: now });
  });
  const task = (name, title, position, more) => {
    const id = `task-stale-${name}`;
    const session = `sess-stale-${name}`;
    state.sessions.push({
      id: session, taskId: id, projectId, pid: 9970 + position, status: 'running', shell: 'bash', cwd: folder,
      startedAt: now, exitCode: null,
    });
    state.tasks.push({
      id, title, description: '', swimlane_id: laneIds['Code Review'], position, agent: 'claude', session_id: session,
      worktree_path: `/mock/worktrees/stale-${name}`, branch_name: `feature/stale-${name}`, pr_number: null, pr_url: null,
      base_branch: 'main', archived_at: null, created_at: now, updated_at: now, ...more,
    });
  };
  // Left with the panel open on a file that has been committed or put back since.
  task('selection', 'Stale Selection Task', 0, {
    detail_view_state: JSON.stringify({ changesOpen: true, changesSelectedFile: 'seed-1/gone.ts' }),
  });
  // Nothing is saved for this one, so its panel is closed until somebody opens it.
  task('loading', 'Stale Loading Task', 1, {});
  return { currentProjectId: projectId };
});
