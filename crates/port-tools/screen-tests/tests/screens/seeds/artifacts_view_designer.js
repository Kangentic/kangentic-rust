// A Design agent that runs for the task. It has a task id of its own, and `designAgentFor` says whose it is.
window.__mockPreConfigure((state) => {
  state.sessions.push({
    id: 'sess-design', taskId: 'design-agent-1', projectId: 'proj-artifacts-view', pid: 9200, status: 'running',
    shell: 'bash', cwd: '/mock/artifacts-view', startedAt: new Date().toISOString(), exitCode: null,
    resuming: false, transient: true, designAgentFor: 'task-art', permissionMode: 'bypassPermissions',
    hasUserInput: ${IS_WRITTEN_TO},
  });
  state.activityCache['sess-design'] = '${ACTIVITY}';
  return {};
});
