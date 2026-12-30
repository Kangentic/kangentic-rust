// What was said to the agent of `one_agent.js` so far, for the window that shows a conversation.
window.__mockPreConfigure(() => {
  const startedAt = new Date().toISOString();
  const agentName = 'Claude Code';
  return {
    transcriptSeeds: {
      'session-one': {
        sessionId: 'session-one', taskId: 'task-one', taskTitle: 'The one task', agentName, startedAt, sessionStatus: 'running',
        source: 'live', sourcePath: '/mock/conversation.jsonl', degraded: false,
        entries: [{ kind: 'user', uuid: 'turn-one', ts: Date.now(), text: 'A message in the conversation' }],
        sessions: [
          { sessionId: 'session-one', agentName, startedAt, exitedAt: null, isolatedSwimlaneId: null, status: 'running' },
        ],
      },
    },
  };
});
