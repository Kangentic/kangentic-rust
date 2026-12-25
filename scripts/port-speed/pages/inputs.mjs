// What both pages draw. The board is that of the web demo, with more tasks and more agents at work.

/** The time in both pages, which is that of the demo's board. */
export const NOW = 1_794_225_608_373;

const AGENTS = 40;

function board(demo, count) {
  const { now: _now, ...data } = structuredClone(demo);
  const lanes = data.board.swimlanes.filter(({ role }) => role !== 'done').map(({ id }) => id);
  const { sessions } = data.session;
  const { tasks } = data.board;
  const byId = (name, make) => Object.fromEntries(Array.from({ length: AGENTS }, (_, index) => [`session-${index}`, make(data.session[name], sessions[index % sessions.length].id)]).filter(([, value]) => value !== undefined));
  const session = { ...data.session, activeSessionId: 'session-0' };
  for (const name of ['sessionUsage', 'sessionActivity', 'sessionActivityReason', 'sessionMessageTrails', 'sessionFirstOutput']) session[name] = byId(name, (from, id) => structuredClone(from[id]));
  session.sessions = Array.from({ length: AGENTS }, (_, index) => ({ ...sessions[index % sessions.length], id: `session-${index}`, taskId: `task-${index}` }));
  data.session = session;
  data.board.tasks = Array.from({ length: count }, (_, index) => ({
    ...structuredClone(tasks[index % tasks.length]), id: `task-${index}`, display_id: index + 1, title: `${tasks[index % tasks.length].title} ${index}`,
    session_id: index < AGENTS ? `session-${index}` : null, swimlane_id: lanes[index % lanes.length], position: Math.floor(index / lanes.length),
  }));
  return data;
}

const START = Date.UTC(2026, 9, 1, 9);
const ANSWER = (index) => `## What I found in part ${index}

The parser reads **every line** and keeps \`the last one\`, so a file of ${index} lines is read twice. See [the notes](https://example.com/${index}).

- The first pass counts the lines
- The second pass splits them, and _drops_ the empty ones
  - which is where the time goes

| Pass | Lines | Time |
| --- | ---: | --- |
| one | ${index} | 12 ms |
| two | ${index * 2} | 40 ms |

\`\`\`ts
const lines = text.split('\\n').filter((line) => line.length > ${index});
\`\`\`
`;

/** Turns of different heights: one line, some lines, and an answer with a tool. */
const turns = (count) => Array.from({ length: count }, (_, index) => {
  const turn = { uuid: `turn-${index}`, ts: START + index * 60_000 };
  if (index % 3 === 0) return { kind: 'user', ...turn, text: `Question ${index}` };
  const blocks = index % 3 === 1
    ? [{ type: 'text', text: ANSWER(index) }]
    : [{ type: 'text', text: `Answer ${index}. ${'It takes some more words to fill a few lines. '.repeat(1 + (index % 5) * 2)}` }, { type: 'tool_use', id: `tool-${index}`, name: 'Read', input: { file_path: `src/file-${index}.ts` } }];
  return { kind: 'assistant', ...turn, model: 'claude-opus-4-8', blocks };
});

/** Every input by the name `measure.js` asks for it. */
export const pageInputs = (demo) => ({
  'board-100': board(demo, 100),
  'board-1000': board(demo, 1000),
  'table-5000': Array.from({ length: 5000 }, (_, index) => ({ id: `row-${index}`, name: `Row ${(index * 7919) % 5000}`, amount: index % 9 === 0 ? null : (index * 31) % 1000 })),
  'markdown-long': [Array.from({ length: 150 }, (_, index) => ANSWER(index)).join('\n')],
  'markdown-many': Array.from({ length: 100 }, (_, index) => ANSWER(index)),
  'conversation-1000': turns(1000),
});
