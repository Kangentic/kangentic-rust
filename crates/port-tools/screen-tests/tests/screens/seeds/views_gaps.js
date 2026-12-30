// Two projects that each hold a task number 3, and one row of the monitor for the task of the second one.
window.__mockMonitorRows = [{
  sessionId: 'sess-there', projectId: 'proj-gap-there', projectName: 'Gap There', taskId: 'task-there',
  taskTitle: 'Far side task', outputPeek: [], displayId: 3, columnName: 'To Do', commandTerminalBranch: null,
  priority: 0, labels: [], prUrl: null, prNumber: null, prState: null, agentName: 'claude', modelDisplayName: null,
  effort: null, permissionMode: null, startedAt: new Date().toISOString(), exitedAt: null, status: 'running',
  activity: 'thinking', activityReason: null, lastEvent: null, contextPercent: null, isolated: false,
  isCommandTerminal: false,
}];
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  const project = (id, name, path, position) => ({
    id, name, path, github_url: null, default_agent: 'claude', group_id: null, position, last_opened: now, created_at: now,
  });
  state.projects.push(
    project('proj-gap-here', 'Gap Here', '/mock/gap-here', 0),
    project('proj-gap-there', ${THERE_NAME}, '/mock/gap-there', 1),
  );
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({ ...lane, id: `lane-gap-${position}`, position, created_at: now });
  });
  const task = (id, projectId, title) => ({
    id, projectId, title, description: '', display_id: 3, swimlane_id: 'lane-gap-0', position: 0, labels: [], priority: 0,
    run_mode: 'agent', agent: null, session_id: null, worktree_path: null, branch_name: null, base_branch: null,
    pr_number: null, pr_url: null, archived_at: null, created_at: now, updated_at: now,
  });
  state.tasks.push(
    task('task-here', 'proj-gap-here', 'Near side task'),
    task('task-there', 'proj-gap-there', 'Far side task'),
  );
  return {
    currentProjectId: 'proj-gap-here',
    searchHits: [{
      kind: 'task', projectId: 'proj-gap-there', projectName: 'Gap There', taskId: 'task-there', displayId: 3,
      taskTitle: 'Far side task', archived: false, snippetField: 'title', snippet: 'Far side task', matchStart: 0, matchEnd: 3,
    }],
  };
});
