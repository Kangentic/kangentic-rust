({ project, lane, task, session, withoutSession, activity, config }) => {
  window.__mockPreConfigure((state) => {
    const now = new Date().toISOString();
    const itsProject = {
      id: 'project-one', name: 'Sample app', path: '/mock/sample-app', github_url: null, default_agent: 'claude',
      last_opened: now, created_at: now, ...project,
    };
    state.projects.push(itsProject);
    Object.assign(state.config, config);
    state.DEFAULT_SWIMLANES.forEach((template, position) => {
      state.swimlanes.push({ ...template, id: `lane-${position}`, position, created_at: now });
    });
    const itsLane = state.swimlanes.find((one) => one.name === (lane ?? 'To Do'));
    if (!itsLane) throw new Error(`no column ${lane}`);
    const itsTask = {
      id: 'task-one', display_id: 1, title: 'The one task', description: '', swimlane_id: itsLane.id, position: 0, agent: 'claude',
      session_id: withoutSession ? null : 'session-one', worktree_path: null, branch_name: null, pr_number: null, pr_url: null,
      base_branch: null, use_worktree: 0, labels: [], priority: 0, attachment_count: 0, archived_at: null, created_at: now,
      updated_at: now, ...task,
    };
    state.tasks.push(itsTask);
    if (!withoutSession) {
      state.sessions.push({
        id: itsTask.session_id, taskId: itsTask.id, projectId: itsProject.id, pid: 9999, status: 'running', shell: 'bash',
        cwd: itsProject.path, startedAt: now, exitCode: null, resuming: false, ...session,
      });
      if (activity) state.activityCache[itsTask.session_id] = activity;
    }
    return { currentProjectId: itsProject.id };
  });
}
