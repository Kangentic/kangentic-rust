window.__mockGitDiff = ${DIFF};
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  state.projects.push({
    id: 'proj-changes-gaps', name: 'Changes Gaps', path: '/mock/changes-gaps', github_url: null,
    default_agent: 'claude', last_opened: now, created_at: now,
  });
  const lanes = {};
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    lanes[lane.name] = 'lane-cg-' + position;
    state.swimlanes.push({ ...lane, id: lanes[lane.name], position, created_at: now });
  });
  ['First diff task', 'Second diff task'].forEach((title, position) => {
    const id = 'task-changes-gaps-' + (position + 1);
    const session = 'sess-changes-gaps-' + (position + 1);
    state.tasks.push({
      id, title, description: 'Seeded task', swimlane_id: lanes['Code Review'], position, agent: 'claude',
      session_id: session, worktree_path: '/mock/worktrees/changes-gaps-' + position,
      branch_name: 'feature/changes-gaps-' + position, pr_number: null, pr_url: null, base_branch: 'main',
      labels: [], priority: 0, archived_at: null, created_at: now, updated_at: now,
    });
    state.sessions.push({
      id: session, taskId: id, projectId: 'proj-changes-gaps', pid: 3000 + position, status: 'running', shell: 'bash',
      cwd: '/mock/changes-gaps', startedAt: now, exitCode: null, resuming: false,
    });
    state.activityCache[session] = 'idle';
  });
  return { currentProjectId: 'proj-changes-gaps' };
});
