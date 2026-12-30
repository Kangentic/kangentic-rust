// A project with the tasks of one case. `TASKS` is a list of these: id, title, lane, and if it has them artifacts (addresses), issues
// (links), prNumber, prUrl (else it is made from the number), description, and running, which gives it an agent.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  const project = 'project-one';
  state.projects.push({
    id: project, name: 'Sample app', path: '/mock/sample-app', github_url: null, default_agent: 'claude', last_opened: now,
    created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach((template, position) => {
    state.swimlanes.push({ ...template, id: `lane-${position}`, position, created_at: now });
  });
  (${TASKS}).forEach((task, position) => {
    const session = task.running ? `session-${task.id}` : null;
    if (session) {
      state.sessions.push({
        id: session, taskId: task.id, projectId: project, pid: 9000 + position, status: 'running', shell: 'bash',
        cwd: '/mock/sample-app', startedAt: now, exitCode: null,
      });
    }
    state.tasks.push({
      id: task.id, display_id: position + 1, title: task.title, description: task.description ?? '',
      swimlane_id: state.swimlanes.find((lane) => lane.name === task.lane).id, position, agent: 'claude', session_id: session,
      worktree_path: null, branch_name: null, base_branch: 'main', archived_at: null, created_at: now, updated_at: now,
      pr_number: task.prNumber ?? null,
      pr_url: task.prUrl ?? (task.prNumber ? `https://github.com/owner/repo/pull/${task.prNumber}` : null),
      artifacts: (task.artifacts ?? []).map((url) => ({ url, name: null, source: 'user', added_at: now })),
      issue_links: task.issues ?? [],
    });
  });
  return { currentProjectId: project };
});
