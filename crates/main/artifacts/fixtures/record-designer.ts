// What a task keeps of its Design agent, and the sessions put together from it.
import Database from 'better-sqlite3';
import { parseDesignAgentConversation } from '../../../../src/main/artifacts/design-agent-conversation';
import { runProjectMigrations } from '../../../../src/main/db/migrations';

const conversation = {
  agentName: 'claude',
  agentSessionId: 'conversation-2',
  sessionId: 'session-2',
  cwd: '/work/trees/one',
  cliTarget: null,
  accountId: null,
  lastTurnMs: null,
};
const stored = JSON.stringify(conversation);
const but = (changes: Record<string, unknown>) => JSON.stringify({ ...conversation, ...changes });

function parse(text: string | null) {
  const parsed = parseDesignAgentConversation(text);
  return { parsed, text: parsed && JSON.stringify(parsed) };
}

/** The rows a task has, each as the statement that writes it. */
const AT = '2026-12-14T0';
const quoted = (value: string | null) => (value === null ? 'NULL' : `'${value.replaceAll("'", "''")}'`);
const task = (id: string, worktree: string | null, kept: string | null) =>
  `INSERT INTO tasks (id, display_id, title, swimlane_id, position, worktree_path, design_agent_conversation, created_at, updated_at) SELECT '${id}', (SELECT COUNT(*) + 1 FROM tasks), 'Task', id, 0, ${quoted(worktree)}, ${quoted(kept)}, '${AT}1:00:00.000Z', '${AT}1:00:00.000Z' FROM swimlanes ORDER BY position LIMIT 1`;
const usage = (session: string, named: string | null, agent: string | null, hour: number, of = 'task-1') =>
  `INSERT INTO design_agent_usage VALUES ('${session}', '${of}', ${quoted(named)}, ${quoted(agent)}, NULL, NULL, NULL, '${AT}${hour}:00:00.000Z', '${AT}${hour}:30:00.000Z', 1.5, NULL, 0, 0, 0, 0)`;
const session = (id: string, cwd: string, target: string | null, hour: number) =>
  `INSERT INTO sessions (id, task_id, session_type, command, cwd, cli_target, started_at) VALUES ('${id}', 'task-1', 'claude_agent', 'claude', '${cwd}', ${quoted(target)}, '${AT}${hour}:00:00.000Z')`;
const wsl = '{"kind":"wsl","distro":"Ubuntu"}';

/** Every session of the first task, and the one each id finds. */
async function records(rows: string[], ids: string[]) {
  // Loaded here, because the agents look at the disk as they load on Linux, where another recording runs.
  const { designAgentSessionRecords, findDesignAgentSessionRecord } = await import('../../../../src/main/artifacts/design-agent-record');
  const database = new Database(':memory:');
  runProjectMigrations(database);
  for (const row of rows) database.exec(row);
  const answer = {
    all: designAgentSessionRecords(database, 'task-1', '/repos/app'),
    found: ids.map((id) => findDesignAgentSessionRecord(database, id, '/repos/app') ?? null),
  };
  database.close();
  return answer;
}

const ids = ['session-1', 'session-2', 'conversation-1', 'conversation-2', 'elsewhere', ''];

export default {
  'design-agent-conversation': {
    call: parse,
    inputs: [
      null, '', '{ not json', '3', 'null', '[]', '"text"', stored,
      '{"agentName":"claude","agentSessionId":"c","sessionId":"s","cwd":""}',
      but({ cliTarget: 7, accountId: {} }), but({ cliTarget: wsl, accountId: 'work caf\u00e9 \u{1f600}' }),
      but({ lastTurnMs: 48_000 }), but({ lastTurnMs: 0 }), but({ lastTurnMs: -1 }), but({ lastTurnMs: '48' }), but({ lastTurnMs: 0.5 }), but({ lastTurnMs: 1e21 }),
      but({ agentName: undefined }), but({ agentSessionId: 4 }), but({ sessionId: undefined }), but({ cwd: undefined }), but({ later: true }),
    ].map((text) => [text]),
  },
  'design-agent-records': {
    call: records,
    inputs: [
      [[], ids],
      [[task('task-1', null, null)], ids],
      // Only a conversation, which has no usage yet.
      [[task('task-1', '/trees/1', stored)], ids],
      [[task('task-1', '/trees/1', but({ cliTarget: wsl }))], ids],
      [[task('task-1', '/trees/1', but({ agentName: 'no-such-agent' }))], ids],
      // Usage of two sessions, one of them the conversation's.
      [[task('task-1', '/trees/1', stored), usage('session-1', 'conversation-1', 'claude', 3), usage('session-2', null, 'claude', 4)], ids],
      [[task('task-1', '/trees/1', stored), usage('session-1', 'conversation-2', 'claude', 3)], ids],
      // No conversation: the folder comes from the task's own newest session, its worktree, or the project.
      [[task('task-1', '/trees/1', null), usage('session-1', 'conversation-1', 'claude', 3), session('own-1', '/old', null, 1), session('own-2', '/new', wsl, 2)], ids],
      [[task('task-1', '/trees/1', null), usage('session-1', null, 'claude', 3)], ids],
      [[task('task-1', null, '{damaged'), usage('session-1', 'conversation-1', 'claude', 3), usage('session-2', 'conversation-1', 'claude', 4)], ids],
      [[usage('session-1', 'conversation-1', 'claude', 3)], ids],
      // An agent that is missing or unknown, and another task's rows.
      [[task('task-1', null, null), usage('session-1', 'conversation-1', null, 3), usage('session-2', 'conversation-2', 'no-such-agent', 4)], ids],
      [[task('task-1', null, null), task('task-2', '/trees/2', but({ sessionId: 'elsewhere' })), usage('session-2', 'conversation-1', 'claude', 4, 'task-2')], ids],
    ],
  },
};
