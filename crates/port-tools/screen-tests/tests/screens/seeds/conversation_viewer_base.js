// What the core reads from the files of an agent. The seeds of conversations and the tests make theirs with these.
window.__turns = {
  user: (uuid, ts, text) => ({ kind: 'user', uuid, ts, text }),
  // A plain text among the blocks is something the agent said.
  assistant: (uuid, ts, ...blocks) => ({
    kind: 'assistant', uuid, ts, model: 'claude-opus-4-8',
    blocks: blocks.map((block) => (typeof block === 'string' ? { type: 'text', text: block } : block)),
  }),
  tool: (id, name, input) => ({ type: 'tool_use', id, name, input }),
  result: (uuid, ts, toolUseId, content, other) => ({ kind: 'tool_result', uuid, ts, toolUseId, content, isError: false, ...other }),
  system: (uuid, ts, subtype, text) => ({ kind: 'system', uuid, ts, subtype, text }),
};

// One session in the list of those that a conversation is made of.
window.__run = (sessionId, other) => {
  const now = new Date().toISOString();
  return { sessionId, agentName: 'Claude Code', startedAt: now, exitedAt: now, isolatedSwimlaneId: null, status: 'exited', ...other };
};

// `entries` is null for an answer that has only what is new.
window.__conversation = (sessionId, entries, other) => ({
  sessionId, taskId: 'task-one', taskTitle: 'The one task', agentName: 'Claude Code', startedAt: new Date().toISOString(),
  sessionStatus: 'exited', source: 'live', sourcePath: `/mock/${sessionId}.jsonl`, degraded: false,
  sessions: [window.__run(sessionId)], ...(entries && { entries }), ...other,
});

// A column that the task was in, with the times at which it came there.
window.__routeColumn = (swimlaneId, name, times) => ({
  swimlaneId, name, color: '#3b82f6', icon: null, role: null, totalMs: 0,
  visits: times.map((time) => ({ startedAt: new Date(time).toISOString(), durationMs: 0 })),
});

// Whichever of its sessions is asked for, the core answers with the whole conversation.
window.__seedConversations = (...conversations) => window.__mockPreConfigure(() => {
  const transcriptSeeds = {};
  for (const conversation of conversations) {
    for (const { sessionId } of [conversation, ...conversation.sessions]) transcriptSeeds[sessionId] = conversation;
  }
  return { transcriptSeeds };
});

// From now on the core gives these answers for a session, one after the other, and then the last one each time. `__knownRevisions` has
// what the page said it knew at each question.
window.__answerConversation = (sessionId, ...answers) => {
  window.__knownRevisions = [];
  window.__mockTranscriptsGetOverride = (input) => {
    if (input.sessionId !== sessionId) return undefined;
    window.__knownRevisions.push(input.knownRevision ?? null);
    return answers[Math.min(window.__knownRevisions.length, answers.length) - 1];
  };
};
