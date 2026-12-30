// The transcript of the first conversation on the map. It names its task, because without one there is no button that opens the task.
window.__mockPreConfigure(() => ({
  transcriptSeeds: {
    'session-0': {
      sessionId: 'session-0',
      taskId: 'task-0',
      taskTitle: 'Conversation 0',
      agentName: 'claude',
      startedAt: '2026-08-17T00:00:00.000Z',
      sessionStatus: 'suspended',
      source: 'live',
      sourcePath: null,
      entries: [{ kind: 'user', uuid: 'u-1', ts: 1700000000000, text: 'hello' }],
      degraded: false,
      unavailableReason: null,
      sessions: [],
      revision: 1,
    },
  },
}));
