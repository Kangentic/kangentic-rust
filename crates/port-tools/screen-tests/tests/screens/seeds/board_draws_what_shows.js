// A small project, which is open, and a large one, each with columns of its own.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  [['small', 'Small one', 2], ['large', 'Large one', 300]].forEach(([id, name, count]) => {
    state.projects.push({
      id, name, path: `/mock/${id}`, github_url: null, default_agent: 'claude', last_opened: now, created_at: now,
    });
    state.DEFAULT_SWIMLANES.forEach((lane, position) => {
      state.swimlanes.push({ ...lane, id: `${id}-lane-${position}`, projectId: id, position, created_at: now });
    });
    const column = state.swimlanes.find((lane) => lane.projectId === id && lane.name === 'Executing');
    const session = `${id}-session`;
    for (let position = 0; position < count; position += 1) {
      const isFirst = position === 0;
      state.tasks.push({
        id: `${id}-task-${position}`, projectId: id, title: `${id} card ${position}`, description: '', swimlane_id: column.id, position,
        agent: isFirst ? 'claude' : null, session_id: isFirst ? session : null, worktree_path: null, branch_name: null, pr_number: null,
        pr_url: null, base_branch: null, archived_at: null, created_at: now, updated_at: now,
      });
    }
    state.sessions.push({
      id: session, taskId: `${id}-task-0`, projectId: id, pid: 2001, status: 'running', shell: 'bash', cwd: `/mock/${id}`, startedAt: now,
      exitCode: null,
    });
    state.activityCache[session] = 'thinking';
  });
  return { currentProjectId: 'small' };
});
