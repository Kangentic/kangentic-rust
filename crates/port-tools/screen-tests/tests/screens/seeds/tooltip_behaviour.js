// Three tasks without a session: a plain one in Code Review, and two in Testing whose pull request is blocked or merged.
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.projects.push({
    id: 'project-one', name: 'Hover Tip Behaviour', path: '/mock/hover-tip-behaviour', github_url: null, default_agent: 'claude',
    last_opened: now, created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({ ...lane, id: `lane-${position}`, position, created_at: now });
  });
  const addTask = (id, title, lane, position, fields) => state.tasks.push({
    id, title, description: '', swimlane_id: state.swimlanes.find((one) => one.name === lane).id, position, agent: 'claude',
    session_id: null, worktree_path: null, branch_name: null, pr_number: null, pr_url: null, base_branch: 'main', archived_at: null,
    created_at: now, updated_at: now, ...fields,
  });
  addTask('task-plain', 'Plain tip task', 'Code Review', 0, {});
  addTask('task-blocked', 'Blocked PR task', 'Testing', 0, {
    branch_name: 'feature/pr-302', pr_number: 302, pr_url: 'https://github.com/owner/repo/pull/302', pr_state: 'open',
    pr_merge_readiness: 'blocked',
  });
  addTask('task-merged', 'Merged PR task', 'Testing', 1, {
    branch_name: 'feature/pr-305', pr_number: 305, pr_url: 'https://github.com/owner/repo/pull/305', pr_state: 'merged',
    pr_merge_readiness: null,
  });
  return { currentProjectId: 'project-one' };
});
