// An agent that works and writes nothing: when it is interrupted, and what follows when that does not help.
import * as hang from '../../../../../src/main/workflows/workflow-hang-check';
import { EXECUTING, NOW, liveSession, scenarios, task, workflow, type App, type Call, type Methods, type World } from './app';
import type { Turns } from './turns';

const MINUTE = 60_000;
const start = Date.parse(NOW);

export const methods: Methods = {
  start: (app: App) => hang.startWorkflowHangCheck(app.context),
  stop: () => hang.stopWorkflowHangCheck(),
  check: (app: App) => hang.checkForHungTurns(app.context),
  checkTwice: async (app: App) => { await Promise.all([hang.checkForHungTurns(app.context), hang.checkForHungTurns(app.context)]); },
};

export const hanging = (turns: Turns = {}, changes: World = {}, more: string[] = []): World => ({
  sessions: [liveSession('s', 't', { agentSessionId: 'talk', cwd: '/a' })],
  sessionAgents: { s: 'planner' },
  activity: { s: 'thinking' },
  ...changes,
  turns: {
    reasons: { s: { kind: 'turn-active' } }, hung: { quietLimitMs: 15 * MINUTE, interruptKeys: '\u001b' }, histories: { talk: '/talk.jsonl' }, writes: { '/talk.jsonl': start - 20 * MINUTE }, ...turns,
  },
  rows: { a: [workflow('w'), task('t', { workflow_id: 'w', swimlane_id: EXECUTING, session_id: 's' }), ...more], ...changes.rows },
});
const world = hanging;
export const check: Call = ['check'];
const minutes = (count: number): Call => ['tick', count * MINUTE];
const session = (changes: Parameters<typeof liveSession>[2]): World => ({ sessions: [liveSession('s', 't', { agentSessionId: 'talk', ...changes })] });

const HANGS: Array<[World, Call[]]> = [
  // The interrupt does not land.
  [world(), [check, check, minutes(1), check, minutes(1), check, minutes(5), check]],
  // It does.
  [world(), [check, minutes(1), ['set', { writes: { '/talk.jsonl': start } }], check, minutes(16), check]],
  [world(), [check, ['set', { writes: {} }], minutes(3), check]],
  [world(), [check, ['set', { subagentWrites: { talk: start } }], minutes(3), check, check]],
  [world(), [check, ['sql', 'a', "UPDATE tasks SET session_id = 'x'"], minutes(3), check, check]],
  [world(), [check, ['sql', 'a', "UPDATE workflows SET state = 'paused'"], minutes(3), check, ['sql', 'a', "UPDATE workflows SET state = 'running'"], check]],
  [world(), [check, ['set', { activity: { s: 'idle' } }], minutes(3), check]],
  [world(), [['checkTwice']]],
  [world(), [['start'], ['start'], minutes(1), minutes(1), minutes(1), ['stop'], ['stop'], minutes(1), check]],
  // It wrote not long ago, or a subagent did.
  [world({ writes: { '/talk.jsonl': start - 15 * MINUTE + 1 } }), [check]],
  [world({ writes: { '/talk.jsonl': start - 15 * MINUTE } }), [check]],
  [world({ subagentWrites: { talk: start - 5 * MINUTE } }), [check]],
  [world({ subagentWrites: { talk: start - 30 * MINUTE } }), [check]],
  [world({ histories: {} }), [check]],
  [world({ writes: {} }), [check]],
  [world({}, { transcripts: { s: '/told.jsonl' } }), [check]],
  // Nobody to look after.
  ...[{ status: 'suspended' as const }, { transient: true }, { workflowId: 'w' }, { agentSessionId: null }, { taskId: 'other' }].map((changes): [World, Call[]] => [world({}, session(changes)), [check]]),
  [world({}, { activity: { s: 'idle' } }), [check]],
  ...[undefined, { kind: 'idle', since: 1 }, { kind: 'permission', since: 1 }, { kind: 'background-shell', count: 1, ids: [] }, { kind: 'subagent', depth: 1 }, { kind: 'tool', pendingCount: 1, currentTool: null }].map((reason): [World, Call[]] => [world({ reasons: reason ? { s: reason } : {} }), [check]]),
  [world({ hung: null }), [check]],
  [world({}, { sessionAgents: {} }), [check]],
  [world({}, { sessionAgents: { s: 'gone' } }), [check]],
  [world({}, {}, ["UPDATE workflows SET state = 'draft'"]), [check]],
  [world({}, {}, ["UPDATE tasks SET session_id = 'x'"]), [check]],
  [world({ drafts: { s: ' x ' } }), [check]],
  [world({ drafts: { s: '  ' } }), [check]],
  [world({}, { pending: { submit: ['t'] } }), [check]],
  [world({}, { pending: { message: ['t'] } }), [check]],
  // Something changes while the file is looked for.
  [world({}, { during: { locate: [['set', { activity: { s: 'idle' } }]] } }), [check]],
  [world({}, { during: { locate: [['sql', 'a', "UPDATE tasks SET session_id = 'x'"]] } }), [check]],
  [world({}, { during: { locate: [['sql', 'a', 'DROP TABLE automation_runs']] } }), [check]],
  [world({}, { fails: ['locate'] }), [check, check]],
  [world({}, { sessions: [liveSession('s', 't', { agentSessionId: 'talk' }), liveSession('s2', 't2', { agentSessionId: 'talk' })], sessionAgents: { s: 'planner', s2: 'planner' }, activity: { s: 'thinking', s2: 'thinking' } }, [task('t2', { workflow_id: 'w', swimlane_id: EXECUTING, session_id: 's2' })]), [['set', { reasons: { s: { kind: 'turn-active' }, s2: { kind: 'turn-active' } } }], check]],
];

export default { hangs: scenarios(methods, HANGS) };
