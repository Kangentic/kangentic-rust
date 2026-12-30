// A conversation of 200 turns with no time stamps. The last 50 are loaded, and the rest is read page by page. A page comes only once the
// test calls `__releasePage`.
window.__mockPreConfigure(() => {
  const now = new Date().toISOString();
  const turn = (index) => ({
    kind: 'user', uuid: `paged-turn-${index}`, text: `PAGED_TURN_${index} with enough words to give the row a little height`,
    origin: { conversationId: 'conv-gap', position: index * 100 },
  });
  const turns = (from, to) => Array.from({ length: to - from }, (_, index) => turn(from + index));

  window.__pagingAnswer = (input) => {
    const from = Math.max(0, Math.min(Math.round((input.position || 0) / 100) - 20, 110));
    const to = from + 40;
    return {
      status: 'ok', conversationId: 'conv-gap', sourceToken: 'jsonl:fixture', startCursor: `j:${from * 100}`,
      endCursor: `j:${to * 100}`, startPosition: from * 100, endPosition: to * 100, totalPosition: 20000,
      reachedStart: from === 0, reachedEnd: false, entries: turns(from, to),
    };
  };
  window.__mockTranscriptsPageOverride = (input) => new Promise((resolve) => {
    window.__releasePage = () => { resolve(window.__pagingAnswer(input)); };
  });
  window.__mockTranscriptsTimelineOverride = (input) => ({
    status: 'ok', conversationId: input.conversationId, samples: [],
  });

  const cut = {
    kind: 'system', uuid: 'kangentic-truncated:conv-gap:15000', subtype: 'truncated', text: 'Earlier turns are not shown.',
    earlierHistory: { conversationId: 'conv-gap', cursor: 'j:15000', position: 15000 },
  };
  return {
    transcriptSeeds: {
      'sess-conv-gap': {
        sessionId: 'sess-conv-gap', taskId: 'task-here', taskTitle: 'Near side task', agentName: 'Claude Code',
        startedAt: now, sessionStatus: 'exited', source: 'live', sourcePath: '/mock/gap.jsonl',
        entries: [cut, ...turns(150, 200)], degraded: false,
        sessions: [{
          sessionId: 'sess-conv-gap', agentName: 'Claude Code', startedAt: now, exitedAt: now, isolatedSwimlaneId: null,
          status: 'exited',
        }],
        conversations: [{
          conversationId: 'conv-gap', totalPosition: 20000, tailStartPosition: 15000, pageable: true, hasTimestamps: false,
        }],
      },
    },
  };
});
