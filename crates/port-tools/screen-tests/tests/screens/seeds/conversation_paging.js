// A conversation of 200 turns, one a minute and each 100 bytes long. The page gets those from 150 on, and has to read all before them.
{
  const { user, system } = window.__turns;
  const start = Date.UTC(2026, 9, 1, 9);
  const at = (index) => start + index * 60_000;
  const conversationId = 'conversation-long';
  const count = 200;
  const loadedFrom = 150;
  const turn = (index) => ({
    ...user(`turn-${index}`, at(index), `PAGED_TURN_${index} with enough words to give the row a little height`),
    origin: { conversationId, position: index * 100 },
  });

  // The task was in Executing, then in Code Review, and in Executing again.
  window.__mockTaskRoutes = {
    'task-one': [
      window.__routeColumn('lane-executing', 'Executing', [at(5), at(160)]),
      window.__routeColumn('lane-review', 'Code Review', [at(20)]),
    ],
  };

  // What the core answers: 40 turns before a cursor, after one, or around a place.
  const answer = ({ direction, cursor, position }) => {
    const place = Number(String(cursor).slice(2)) / 100;
    const from = {
      before: place - 40,
      after: place,
      around: Math.min(Math.round((position || 0) / 100) - 20, loadedFrom - 40),
    }[direction];
    const first = Math.max(0, from);
    const end = Math.min(direction === 'around' ? first + 40 : from + 40, loadedFrom);
    return {
      status: 'ok', conversationId, sourceToken: 'jsonl:fixture', startCursor: `j:${first * 100}`, endCursor: `j:${end * 100}`,
      startPosition: first * 100, endPosition: end * 100, totalPosition: count * 100,
      reachedStart: first === 0, reachedEnd: end >= loadedFrom,
      entries: Array.from({ length: end - first }, (_, index) => turn(first + index)),
    };
  };

  // What happens to each read in this direction from now on, or in all of them. The last step is for all that follow. `__release` lets a
  // read that is held have its answer.
  window.__planReads = (direction, steps) => {
    let reads = 0;
    window.__mockTranscriptsPageOverride = (input) => {
      if (direction && input.direction !== direction) return answer(input);
      const step = steps[Math.min(reads, steps.length - 1)];
      reads += 1;
      const given = step.give ?? step.holdThen ?? answer(input);
      if (step !== 'hold' && !step.holdThen) return given;
      return new Promise((resolve) => { window.__release = () => resolve(given); });
    };
  };
  window.__planReads(null, ['answer']);

  // A turn that is looked up is in the page around this place.
  window.__planLookup = (position, isHeld) => {
    window.__mockTranscriptsLocateOverride = () => {
      const { status, ...page } = answer({ direction: 'around', position });
      const found = { status: 'found', page };
      return isHeld ? new Promise((resolve) => { window.__release = () => resolve(found); }) : found;
    };
  };

  // When each tenth turn was.
  window.__mockTranscriptsTimelineOverride = (input) => ({
    status: 'ok', conversationId: input.conversationId,
    samples: Array.from({ length: count / 10 }, (_, index) => ({ position: index * 1000, ts: at(index * 10) })),
  });

  const cursor = `j:${loadedFrom * 100}`;
  const position = loadedFrom * 100;
  const more = {
    ...system(`kangentic-truncated:${conversationId}:${position}`, at(loadedFrom), 'truncated',
      'Earlier 14.6 KB of this conversation are not shown (the transcript is 19.5 KB).'),
    earlierHistory: { conversationId, cursor, position },
  };
  window.__seedConversations(
    window.__conversation('session-long', [
      more,
      ...Array.from({ length: count - loadedFrom }, (_, index) => turn(loadedFrom + index)),
    ], {
      conversations: [{
        conversationId, totalPosition: count * 100, tailStartPosition: position, pageable: true, hasTimestamps: true,
      }],
    }),
    // One that is there as a whole.
    window.__conversation('session-short', [turn(0), turn(1), turn(2)]),
  );
}
