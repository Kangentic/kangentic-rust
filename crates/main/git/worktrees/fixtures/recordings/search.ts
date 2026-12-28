import Database from 'better-sqlite3';
import type { TranscriptSearchHit } from '../../../../../../src/main/retrieval/memory-search';
import type { Project } from '../../../../../../src/shared/types';

// Loaded when a recording needs it: it brings every agent adapter along, and one of them looks at the disk on Linux.
const core = () => import('../../../../../../src/main/search/search-core');

interface SeededProject {
  id: string;
  name: string;
  path: string;
  remote?: { hostId: string; path: string };
  /** id, display_id, title, description, archived_at */
  tasks?: Array<[string, number, string, string, string | null]>;
  /** id, title, description, position */
  backlog?: Array<[string, string, string, number]>;
  /** id, task_id, session_type, started_at, status */
  sessions?: Array<[string, string, string, string, string]>;
}

interface Scenario {
  query: string;
  projects: SeededProject[];
  includeProjectHits?: boolean;
  findable?: SeededProject[];
  conversation?: TranscriptSearchHit[];
}

const COLUMNS = {
  tasks: 'id, display_id, title, description, archived_at',
  backlog_tasks: 'id, title, description, position',
  sessions: 'id, task_id, session_type, started_at, status',
};

function seeded(project: SeededProject): Database.Database {
  const database = new Database(':memory:');
  const rows = { tasks: project.tasks, backlog_tasks: project.backlog, sessions: project.sessions };
  for (const [table, columns] of Object.entries(COLUMNS)) {
    database.exec(`CREATE TABLE ${table} (${columns})`);
    for (const row of rows[table as keyof typeof rows] ?? []) {
      database.prepare(`INSERT INTO ${table} (${columns}) VALUES (${row.map(() => '?').join(', ')})`).run(...row);
    }
  }
  return database;
}

const projectOf = ({ id, name, path, remote }: SeededProject) => ({ id, name, path, remote: remote ?? null }) as Project;

const search = async (scenario: Scenario) => {
  const { runSearchEverything } = await core();
  const databases = new Map(scenario.projects.map((project) => [project.id, seeded(project)]));
  const hits = await runSearchEverything({
    query: scenario.query,
    projects: scenario.projects.map(projectOf),
    includeProjectHits: scenario.includeProjectHits ?? false,
    projectsForProjectHits: scenario.findable?.map(projectOf),
    getDb: (projectId) => databases.get(projectId)!,
    conversationSearch: scenario.conversation && { enabled: true, search: async () => scenario.conversation! },
  });
  // A hit is never written as JSON, so the order of its keys says nothing.
  return hits.map((hit) => Object.fromEntries(Object.entries(hit).sort(([first], [second]) => (first < second ? -1 : 1))));
};

const many = <Row>(count: number, row: (index: number) => Row): Row[] => Array.from({ length: count }, (_, index) => row(index));

const ARCHIVED = '2026-04-15T00:00:00.000Z';

const alpha: SeededProject = {
  id: 'alpha',
  name: 'Alpha',
  path: '/repos/alpha',
  tasks: [
    ['a1', 1, 'Frobnicate the widget', 'unrelated body', null],
    ['a2', 2, 'Unrelated heading', 'Here we FROBNICATE\n\n  twice: frobnicate', null],
    ['a3', 3, 'Old frobnicate task', '', ARCHIVED],
    ['a4', 4, 'Exact four', '', null],
    ['a41', 41, 'Forty one', `${'long '.repeat(40)}frobnicate${' tail'.repeat(40)}`, null],
    ['a40', 40, 'Forty, archived', 'none', ARCHIVED],
    ['a400', 400, 'T'.repeat(200), '', null],
  ],
  backlog: [
    ['b1', 'Later', 'frobnicate #4', 0],
    ['b2', 'Frobnicate later', '', 2],
    ['b3', 'And frobnicate', '', 1],
  ],
  sessions: [
    ['s1', 'a1', 'claude_agent', '2026-05-01T00:00:00.000Z', 'running'],
    ['s2', 'a1', 'claude_agent', '2026-05-02T00:00:00.000Z', 'queued'],
    ['s3', 'a1', 'claude_agent', '2026-05-03T00:00:00.000Z', 'exited'],
  ],
};

const beta: SeededProject = {
  id: 'beta',
  name: 'frobnicate-toolkit',
  path: 'C:\\repos\\beta',
  tasks: [['x4', 4, 'Beta four frobnicate', '', null]],
};

const remote: SeededProject = {
  id: 'gamma',
  name: 'Gamma',
  path: '/shells/gamma',
  remote: { hostId: 'host-1', path: '/home/dev/frobnicate' },
};

const crowded = (id: string, count: number): SeededProject => ({
  id,
  name: id,
  path: `/repos/${id}`,
  // A title only on every third, so the first thirty rows hold both kinds.
  tasks: many(count, (index) => [`${id}-${index}`, 1000 + index, index % 3 ? 'plain' : `crowd ${index}`, `crowd of ${index}`, null]),
  backlog: many(count, (index) => [`${id}-b${index}`, index % 3 ? 'plain' : `crowd ${index}`, `crowd of ${index}`, index]),
});

const conversation = (sessionId: string, projectId: string, taskId: string | null): TranscriptSearchHit => ({
  chunkId: 501,
  projectId,
  projectName: 'Alpha',
  sessionId,
  taskId,
  taskTitle: 'Frobnicate',
  agentName: 'Claude Code',
  role: 'assistant',
  turnUuid: taskId && 'turn-1',
  turnTs: taskId && 1717000000000,
  snippet: 'a frobnicate hit',
  matchStart: 2,
  matchEnd: 12,
  score: 1 / 61,
  matchKind: taskId ? 'hybrid' : 'lexical',
  matchCount: 3,
} as TranscriptSearchHit);

const SCENARIOS: Scenario[] = [
  { query: ' \n ', projects: [alpha], includeProjectHits: true },
  { query: '  frobnicate ', projects: [alpha, beta], includeProjectHits: true },
  { query: 'FROBNICATE', projects: [alpha], includeProjectHits: true, findable: [alpha, beta, remote] },
  { query: 'frobnicate', projects: [beta], findable: [beta] },
  { query: 'repos', projects: [], includeProjectHits: true, findable: [alpha, beta, remote] },
  { query: 'crowd', projects: [crowded('one', 25), crowded('two', 25)], includeProjectHits: true },
  { query: 'p', projects: [], includeProjectHits: true, findable: many(12, (index) => ({ ...alpha, id: `p${index}` })) },
  { query: '#4', projects: [alpha, beta], includeProjectHits: true, findable: [beta] },
  { query: '#04', projects: [alpha] },
  { query: '#9', projects: [alpha] },
  { query: '#1', projects: [crowded('one', 35), crowded('two', 1)] },
  { query: '4', projects: [alpha] },
  { query: '#4a', projects: [alpha] },
  {
    query: 'nothing here',
    projects: [alpha],
    conversation: [conversation('s1', 'alpha', 'a1'), conversation('s2', 'alpha', null), conversation('s3', 'alpha', 'a1'), conversation('s1', 'gone', 'a1')],
  },
  { query: '#4', projects: [alpha], conversation: [conversation('s1', 'alpha', 'a1')] },
  // No task has the number, and text that holds it is no hit either.
  {
    query: '#9',
    projects: [{ ...alpha, tasks: [...alpha.tasks!, ['a5', 5, 'After #9', 'as in #9', null]], backlog: [['b9', 'Also #9', '', 0]] }],
    conversation: [conversation('s1', 'alpha', 'a1')],
  },
];

const LONG = `${'before '.repeat(12)}needle${' after'.repeat(12)}`;

export const recordings = {
  'search-snippet': {
    call: async (haystack: string, start: number, end: number) => (await core()).buildSnippet(haystack, start, end),
    inputs: [
      ['', 0, 0],
      ['a needle here', 2, 8],
      [LONG, 84, 90],
      [LONG, 0, 0],
      ['x'.repeat(60) + 'needle' + 'y'.repeat(60), 60, 66],
      ['x'.repeat(61) + 'needle' + 'y'.repeat(61), 61, 67],
      ['a \n\t  b\u00a0\u3000needle', 8, 14],
      ['\u{1f600}'.repeat(40) + 'needle', 80, 86],
      ['short', 70, 76],
    ],
  },
  'search-match': {
    call: async (text: string, needle: string) => (await core()).findFirstMatch(text, needle),
    inputs: [
      ['', ''],
      ['', 'a'],
      ['abc', ''],
      ['Some Needle and needle', 'needle'],
      ['\u{1f600}\u{1f600} Needle', 'needle'],
      ['\u0130\u0130 Needle', 'needle'],
      ['STRASSE stra\u00dfe', 'stra\u00dfe'],
      ['\u039f\u03a3 needle', '\u03bf\u03c2'],
      ['nothing', 'needle'],
    ],
  },
  // No session has an events file, because a recording cannot stream one.
  'search-everything': { call: search, inputs: SCENARIOS.map((scenario) => [scenario]), files: {} },
};
