// A conversation of five turns. All times are minutes after the first move of the task.
{
  const { user, assistant, system } = window.__turns;
  const minute = (minutes) => Date.parse('2026-10-20T17:51:00.000Z') + minutes * 60_000;
  const turns = [
    user('turn-before', minute(-5), 'BEFORE_THE_LOG'),
    assistant('turn-first', minute(1), 'EXEC_ONE'),
    system('turn-boundary', minute(21), 'session_boundary', 'New session'),
    assistant('turn-review', minute(21), 'REVIEW_ONE'),
    assistant('turn-second', minute(31), 'EXEC_TWO'),
    // Only a conversation that goes on has this one.
    assistant('turn-late', minute(32), 'ISOLATED_LATE'),
  ];

  // The columns the task was in, each with its id, its name and the minutes at which the task came there.
  window.__setRoute = (columns) => {
    window.__mockTaskRoutes = {
      'task-one': columns.map(([id, name, minutes]) => window.__routeColumn(id, name, minutes.map(minute))),
    };
  };

  // Each isolated column had a session of its own.
  window.__begin = (columns, isolated) => {
    window.__setRoute(columns);
    const own = window.__run('session-tabs');
    const sessions = [
      own,
      ...isolated.map((isolatedSwimlaneId, index) => window.__run(`session-isolated-${index}`, { isolatedSwimlaneId })),
    ];
    window.__seedConversations(window.__conversation('session-tabs', turns.slice(0, 5), { sessions }));
    window.__mockPreConfigure(() => ({ transcriptSessionsByTask: { 'task-one': sessions } }));

    // The agent runs, and at the next question the core has these turns. The isolated sessions may be in the list or not yet.
    window.__goOn = (revision, uuids, hasIsolated) => {
      const answer = window.__conversation('session-tabs', turns.filter((turn) => uuids.includes(turn.uuid)), {
        revision, startedAt: own.startedAt, sessionStatus: 'running', sessions: hasIsolated ? sessions : [own],
      });
      window.__mockTranscriptsGetOverride = (input) => (input.sessionId === 'session-tabs' ? answer : undefined);
    };
  };

  // From now on the core cannot say where the task was.
  window.__failRoute = () => {
    window.__failedReads = 0;
    window.electronAPI.sessions.getTaskRoute = async () => {
      window.__failedReads += 1;
      throw new Error('no route');
    };
  };
}
