// One task whose agent works, on the board and in the Agent Monitor.
window.__mockMonitorRows = [{
  sessionId: 'sess-mark-gap', projectId: 'proj-mark-gap', projectName: 'Mark Gap', taskId: 'task-mark-gap',
  taskTitle: 'Marked task', outputPeek: [], displayId: 1, columnName: 'Executing', commandTerminalBranch: null,
  priority: 0, labels: [], prUrl: null, prNumber: null, prState: null, agentName: 'claude', modelDisplayName: null,
  effort: null, permissionMode: null, startedAt: new Date().toISOString(), exitedAt: null, status: 'running',
  activity: 'thinking', activityReason: null, lastEvent: null, contextPercent: null, isolated: false,
  isCommandTerminal: false,
}];
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  const project = 'proj-mark-gap';
  const session = 'sess-mark-gap';
  const task = 'task-mark-gap';
  const path = '/mock/mark-gap';
  state.projects.push({
    id: project, name: 'Mark Gap', path, github_url: null, default_agent: 'claude', last_opened: now, created_at: now,
  });
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    state.swimlanes.push({ ...lane, id: `lane-mark-gap-${position}`, position, created_at: now });
  });
  const executing = state.swimlanes.find((lane) => lane.name === 'Executing');
  state.sessions.push({
    id: session, taskId: task, projectId: project, pid: 9999, status: 'running', shell: 'bash', cwd: path, startedAt: now, exitCode: null,
  });
  state.activityCache[session] = 'thinking';
  state.tasks.push({
    id: task, title: 'Marked task', description: '', swimlane_id: executing.id, position: 0, agent: 'claude', session_id: session,
    worktree_path: null, branch_name: null, pr_number: null, pr_url: null, base_branch: null, archived_at: null,
    created_at: now, updated_at: now,
  });
  return { currentProjectId: project };
});
