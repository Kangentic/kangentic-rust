{
  const { user, assistant, tool, result, system } = window.__turns;
  const now = Date.now();
  const alone = (sessionId, entries, other) => window.__conversation(sessionId, entries, { taskId: null, ...other });
  const empty = (sessionId, unavailableReason) => alone(sessionId, [], {
    taskTitle: '', agentName: '', source: 'none', sourcePath: null, unavailableReason, sessions: [],
  });

  // The task had two agents, one after the other. The turns of the first have every kind of row.
  const whole = window.__conversation('session-newer', [
    user('turn-user', now, 'USER_QUESTION_ALPHA'),
    assistant('turn-assistant', now + 1,
      'ASSISTANT_TEXT_ALPHA',
      { type: 'thinking', text: 'INNER_THOUGHT_ALPHA' },
      tool('tool-read', 'Read', { file: 'auth.ts' }),
      tool('tool-edit', 'Edit', { file_path: '/mock/greet.ts', old_string: 'const value = 1;', new_string: 'const value = 2;' })),
    result('turn-result', now + 2, 'tool-read', 'TOOL_RESULT_BODY_ALPHA'),
    system('turn-system', now + 3, 'compaction', 'compacted'),
    result('turn-orphan', now + 4, 'tool-gone', 'ORPHAN_RESULT_ALPHA', { isError: true }),
    system('turn-boundary', now + 10, 'session_boundary', 'New session'),
    user('turn-user-newer', now + 11, 'USER_QUESTION_BRAVO'),
  ], {
    taskTitle: 'Wire the auth flow',
    sessions: [window.__run('session-older'), window.__run('session-newer', { exitedAt: null })],
  });

  // Many short columns, because each has a border and a margin that no line break takes away.
  const columns = Array.from({ length: 30 }, (_, index) => index + 1);
  const line = (cells) => `| ${cells.join(' | ')} |`;
  const wide = [
    line(columns.map((column) => `Col${column}`)),
    line(columns.map(() => '---')),
    line(columns.map((column) => `Val${column}`)),
    '',
    `WidetableUnbreakableToken${'AndItKeepsGoing'.repeat(14)}EndMarker`,
  ].join('\n');

  window.__seedConversations(
    whole,
    // Put together from the search index, because the file is gone.
    alone('session-degraded', [user('turn-degraded', now, 'DEGRADED_TEXT')], { source: 'index', sourcePath: null, degraded: true }),
    // From the copy that the app keeps.
    alone('session-archived', [
      user('turn-archived', now, 'ARCHIVED_QUESTION'),
      assistant('turn-archived-tool', now + 1, tool('tool-archived', 'Read', { file_path: 'auth.ts' })),
    ], { source: 'archive', sourcePath: null, archivedAgentName: 'Claude Code' }),
    // Both at once.
    alone('session-degraded-archived', [user('turn-both', now, 'DEGRADED_ARCHIVED_TEXT')], {
      source: 'index', sourcePath: null, degraded: true, archivedAgentName: 'Claude Code',
    }),
    // Two turns of the agent in a row, each with nothing but a tool.
    alone('session-consecutive', [
      assistant('turn-first', now, tool('tool-first', 'Glob', { pattern: '*.md' })),
      result('turn-first-result', now + 1, 'tool-first', 'README.md'),
      assistant('turn-second', now + 2, tool('tool-second', 'Read', { file_path: 'README.md' })),
      result('turn-second-result', now + 3, 'tool-second', 'CONSECUTIVE_RESULT_TEXT'),
    ]),
    alone('session-paragraphs', [assistant('turn-paragraphs', now, '## HEADING_ALPHA\n\nPARAGRAPH_BODY_ALPHA.')]),
    // The first and the last turn have one id.
    alone('session-twice', [
      user('turn-shared', now, 'DUPUUID_FIRST'),
      assistant('turn-unique', now, 'DUPUUID_MIDDLE'),
      user('turn-shared', now, 'DUPUUID_REPLAY'),
    ]),
    alone('session-command', [
      user('turn-command', now, '/code-review'),
      user('turn-after-command', now + 1, 'CMDANCHOR_CONTENT'),
    ]),
    alone('session-wide', [assistant('turn-wide', now, wide)]),
    // Two plans. The app approved the first, whose text comes with the result, and the user the second, whose text is in the call.
    alone('session-plan', [
      assistant('turn-plan-automatic', now, 'The plan is ready.', tool('tool-plan-automatic', 'ExitPlanMode', {})),
      result('turn-plan-automatic-result', now + 1, 'tool-plan-automatic', 'User has approved your plan.', {
        approval: 'automatic', plan: '## Context\nPLAN_CONTEXT_ALPHA\n\n## Approach\n- PLAN_STEP_ALPHA',
      }),
      assistant('turn-plan-user', now + 2,
        tool('tool-plan-user', 'ExitPlanMode', { plan: 'PLAN_BRAVO_BODY', planFilePath: '/mock/plans/bravo.md' })),
      result('turn-plan-user-result', now + 3, 'tool-plan-user', 'User has approved your plan.', { approval: 'user' }),
    ]),
    empty('session-unsupported', 'unsupported_agent'),
    empty('session-unwritten', 'no_agent_session_id'),
    empty('session-missing', 'file_missing'),
  );

  window.__mockPreConfigure(() => ({
    transcriptSessionsByTask: { 'task-one': whole.sessions },
    searchHits: [{
      kind: 'conversation', projectId: 'project-one', projectName: 'Sample app', taskId: 'task-one', taskTitle: 'Wire the auth flow',
      sessionId: 'session-older', agentName: 'Claude Code', chunkId: 1, turnUuid: 'turn-assistant', turnKind: 'assistant', turnTs: now,
      score: 0.95, matchKind: 'lexical', snippet: 'We reworked the auth flow', matchStart: 15, matchEnd: 19,
    }],
  }));
}
