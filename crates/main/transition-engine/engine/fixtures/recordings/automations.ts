// Which rows of a column the engine runs, what it tells them of the task and the move, and what it asks of the
// Automation agent. The database, the engine and what runs the rows are the original's. Two of its automations are
// replaced with ones that write down what they get, and the Automation agent is made up.
import type Database from 'better-sqlite3';
import { agentRegistry } from './agents';
import { automationRegistry } from '../../../../../../src/main/automations/automation-registry';
import { reviseSentRun } from '../../../../../../src/main/automations/sent-message-runs';
import type { AutomationContext } from '../../../../../../src/main/automations/shared/automation-adapter';
import { AttachmentRepository } from '../../../../../../src/main/db/repositories/attachment-repository';
import { AutomationRepository } from '../../../../../../src/main/db/repositories/automation-repository';
import { AutomationRunRepository } from '../../../../../../src/main/db/repositories/automation-run-repository';
import { devPortRepository } from '../../../../../../src/main/db/repositories/dev-port-repository';
import { SessionRepository } from '../../../../../../src/main/db/repositories/session-repository';
import { SwimlaneRepository } from '../../../../../../src/main/db/repositories/swimlane-repository';
import { TaskRepository } from '../../../../../../src/main/db/repositories/task-repository';
import type { SessionManager } from '../../../../../../src/main/pty/session-manager';
import type { TerminalSubmit } from '../../../../../../src/main/pty/terminal-submit';
import { setRemoteProjectLookup } from '../../../../../../src/main/remote/host-paths';
import { TransitionEngine } from '../../../../../../src/main/transition-engine/transition-engine';
import type { AutomationTrigger, Swimlane, Task } from '../../../../../../src/shared/types';
import { DONE, EXECUTING, NOW, PLANNING, id, row, session, task } from '../../../../db/repositories/fixtures/record/harness';
import { openProject } from './cleanup';

const TASK = 'task-1234567890';

interface Answer { met: boolean; reason: string | null; callId: string | null }

/** The columns are named by their ids. */
type Step =
  | {
    run: {
      column: string;
      trigger: AutomationTrigger;
      from?: string;
      to?: string;
      onlyIds?: string[];
      onlyRowsNeedingAgent?: boolean;
      /** The runs of the rows that went out with the move, by row. */
      delivered?: Record<string, string>;
      answers?: Record<string, Answer>;
      reply?: string | null;
    };
  }
  /** Runs one row again. */
  | { again: { row: string; reply?: string | null } }
  /** Whether the agent is first in the column. */
  | { first: string }
  /** Asks some rows' conditions outside a group. */
  | { check: { column: string; trigger: AutomationTrigger; rows: string[]; from?: string; to?: string } }
  /** A message that went out with a move is known to have failed, before its run is written. */
  | { failed: { run: string; reason: string } }
  | { sql: string };

interface Story {
  sql?: string[];
  config?: Record<string, unknown>;
  /** The project is on a host. */
  onHost?: boolean;
  devPort?: number;
  /** What the Automation agent answers. */
  conditions?: { answers: Record<string, Answer> } | { gap: { reason: string; cause: 'unavailable' | 'failed' | 'stopped'; callId?: string | null } };
  steps: Step[];
}

function sorted(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(sorted);
  if (value === null || typeof value !== 'object') return value;
  const members = Object.entries(value).filter(([, member]) => member !== undefined);
  return Object.fromEntries(members.sort(([left], [right]) => (left < right ? -1 : 1)).map(([key, member]) => [key, sorted(member)]));
}

/** What an automation is told, without the functions it is given. */
const seen = (context: AutomationContext) => sorted({
  task: { id: context.task.id, worktreePath: context.task.worktree_path },
  column: context.column.name,
  fromColumn: context.fromColumn?.name ?? null,
  toColumn: context.toColumn?.name ?? null,
  trigger: context.trigger,
  cwd: context.cwd,
  onHost: typeof context.runOnHost === 'function',
  projectId: context.projectId,
  projectPath: context.projectPath,
  projectName: context.projectName,
  templateVars: context.templateVars,
  runId: context.runId,
});

async function tell(story: Story) {
  const { sql = [], config = {}, onHost = false, devPort, conditions, steps } = story;
  const db: Database.Database = openProject([CARD, ...sql]);
  const log: unknown[] = [];
  for (const type of ['notify', 'send_message']) {
    const adapter = automationRegistry.getOrThrow(type as never);
    Object.assign(adapter, {
      execute: async (_config: unknown, context: AutomationContext) => {
        log.push(['ran', type, seen(context)]);
        return { detail: 'Ran' };
      },
    });
  }
  Object.assign(devPortRepository, { getByTaskId: () => (devPort ? { port: devPort } : null) });
  setRemoteProjectLookup(onHost ? () => ({ hostId: 'host-1234567', path: '/home/dev/project' }) as never : null);
  const engineConfig = {
    permissionMode: 'default', projectPath: '/repo', projectId: 'project-1', projectName: 'Repo', designGuide: '',
    gitConfig: { defaultBaseBranch: 'main' }, defaultAgent: 'fake', cliPathOverrides: {}, executionServers: {}, execution: {}, launchOptions: {},
    ...config,
  };
  const [tasks, columns, runs] = [new TaskRepository(db), new SwimlaneRepository(db), new AutomationRunRepository(db)];
  const automations = new AutomationRepository(db);
  const engine = new TransitionEngine(
    {} as SessionManager, {} as TerminalSubmit, tasks, () => engineConfig as never, new SessionRepository(db), new AttachmentRepository(db), automations, runs,
    {
      checkConditions: async (input, limits, call) => {
        log.push(['asked', input, limits?.timeoutMs ?? null, call]);
        if (!conditions) throw new Error('nothing was to be asked');
        if ('gap' in conditions) return { ok: false, ...conditions.gap };
        return { ok: true, answers: new Map(Object.entries(conditions.answers)), agentName: 'fake', callId: null };
      },
    },
  );
  const card = tasks.getById(TASK) as Task;
  const column = (columnId: string) => columns.getById(columnId) as Swimlane;
  const side = (columnId: string | undefined) => (columnId ? column(columnId) : null);
  const signal = new AbortController().signal;
  const unused = { signal, deliverToAgent: async () => undefined, showNotification: () => undefined };

  const take = async (step: Step): Promise<unknown> => {
    if ('sql' in step) { db.exec(step.sql); return null; }
    if ('first' in step) return engine.agentStartsFirstOnEnter({ id: step.first });
    if ('failed' in step) {
      reviseSentRun(runs, step.failed.run, { outcome: 'failed', reason: step.failed.reason } as never);
      return null;
    }
    if ('again' in step) {
      const automation = automations.getById(step.again.row);
      if (!automation) throw new Error(`there is no ${step.again.row}`);
      return engine.executeSingleAutomation(card, column(automation.swimlane_id), automation, { ...unused, agentReply: step.again.reply });
    }
    if ('check' in step) {
      const { column: columnId, trigger, rows, from, to } = step.check;
      const asked = rows.map((rowId) => automations.getById(rowId)).filter((automation) => automation !== undefined && automation !== null);
      const answer = await engine.checkRowConditions(card, column(columnId), trigger, asked, { fromColumn: side(from), toColumn: side(to) }, { timeoutMs: 5_000 });
      return answer.ok ? { ok: true, answers: Object.fromEntries(answer.answers) } : answer;
    }
    const { column: columnId, trigger, from, to, onlyIds, onlyRowsNeedingAgent, delivered, answers, reply } = step.run;
    return engine.executeTransition(card, column(columnId), trigger, {
      ...unused,
      fromColumn: side(from),
      toColumn: side(to),
      onlyIds: onlyIds && new Set(onlyIds),
      onlyRowsNeedingAgent,
      alreadyDelivered: delivered && new Map(Object.entries(delivered)),
      conditionAnswers: answers && new Map(Object.entries(answers)),
      agentReply: reply,
    });
  };
  const summaries: unknown[] = [];
  try {
    for (const step of steps) summaries.push(await take(step));
  } finally {
    setRemoteProjectLookup(null);
  }
  const written = 'SELECT id, automation_id, trigger, status, detail, condition_met, condition_reason, final_line_met, background_call_id FROM automation_runs ORDER BY rowid';
  return { answers: summaries, log, runs: db.prepare(written).all() };
}

// The registry is only loaded for the recorder's sake: see `agents.ts`.
void agentRegistry;

const WORKTREE = '/repo/.kangentic/worktrees/12';
/** Its agent runs, so no row has to start one. */
const CARD = [
  task(TASK, { display_id: 12, title: 'Fix the login', description: 'It loses the text.', swimlane_id: EXECUTING, worktree_path: WORKTREE, branch_name: 'fix-login' }),
  session('session-1', TASK),
  `UPDATE tasks SET session_id = 'session-1', labels = '["ui"]', pr_url = 'http://pr/7', pr_state = 'open' WHERE id = '${TASK}'`,
].join('; ');
const automation = (name: string, position: number, values: object = {}) =>
  row('column_automations', { id: name, swimlane_id: EXECUTING, name, type: 'notify', trigger: 'enter', position, config_json: '{}', created_at: 't', updated_at: 't', ...values });
const TWO = [automation('tell', 0), automation('ask', 1, { type: 'send_message', config_json: '{"message":"Go on."}' })];
const OFF = `UPDATE tasks SET automations_disabled = 1 WHERE id = '${TASK}'`;
const YES: Answer = { met: true, reason: 'It is.', callId: 'call-1' };
const NO: Answer = { met: false, reason: 'It is not.', callId: 'call-1' };
const enter = { column: EXECUTING, trigger: 'enter', from: PLANNING, to: EXECUTING } as const;
const CONDITIONS = [
  automation('always', 0),
  automation('if-ready', 1, { condition: '{{title}} is ready for {{toColumn}} after {{fromColumn}}{{nothing}}' }),
  automation('if-asked', 2, { condition: 'They asked. {{agentReply}}' }),
];
const atEnd = (row: string) => row.replace("'enter'", "'turn_end'");

const GROUPS: Story[] = [
  { sql: [...TWO, automation('off', 2, { enabled: 0 }), automation('later', 0, { trigger: 'exit' }), automation('elsewhere', 0, { swimlane_id: PLANNING })], steps: [{ run: enter }] },
  { sql: TWO, steps: [{ run: { column: EXECUTING, trigger: 'enter' } }] },
  { sql: TWO, steps: [{ run: { ...enter, onlyIds: ['ask'] } }, { run: { ...enter, onlyIds: [] } }, { run: { ...enter, onlyIds: ['tell'], onlyRowsNeedingAgent: true } }, { run: { ...enter, onlyRowsNeedingAgent: true } }] },
  { steps: [{ run: enter }] },
  // A type of a later version needs no agent.
  { sql: [automation('new', 0, { type: 'send_mail' })], steps: [{ run: { ...enter, onlyRowsNeedingAgent: true } }, { first: EXECUTING }] },
  { sql: TWO, onHost: true, devPort: 7301, steps: [{ run: enter }] },
  { sql: TWO, config: { projectName: undefined, projectPath: null }, steps: [{ run: enter }] },
  // Done has no worktree when a task enters it. It has one when a task leaves.
  {
    sql: [automation('tell', 0, { swimlane_id: DONE }), automation('bye', 0, { swimlane_id: DONE, trigger: 'exit' })],
    steps: [{ run: { column: DONE, trigger: 'enter', from: EXECUTING, to: DONE } }, { run: { column: DONE, trigger: 'exit', from: DONE, to: EXECUTING } }],
  },
  {
    sql: [row('task_attachments', { id: 'file', task_id: TASK, filename: 'a.png', file_path: '/repo/.kangentic/tasks/a.png', media_type: 'image/png', size_bytes: 1, created_at: 't' }), automation('tell', 0, { trigger: 'turn_end' })],
    steps: [{ run: { column: EXECUTING, trigger: 'turn_end', reply: 'All done.' } }, { run: { column: EXECUTING, trigger: 'turn_end', reply: null } }],
  },
  // Who has no last message at all is told so, and who could not read it is told that.
  {
    sql: [automation('match', 0, { trigger: 'turn_end', final_line: 'Ready*' })],
    steps: [{ run: { column: EXECUTING, trigger: 'turn_end' } }, { run: { column: EXECUTING, trigger: 'turn_end', reply: null } }, { run: { column: EXECUTING, trigger: 'turn_end', reply: 'Hm.\nReady to go' } }],
  },
  { sql: [...TWO, automation('bye', 0, { trigger: 'exit' }), automation('end', 0, { trigger: 'turn_end' })], steps: [{ again: { row: 'bye' } }, { again: { row: 'ask' } }, { again: { row: 'end', reply: 'All done.' } }] },
  // The move sent one of the messages, and it is known by now that it failed.
  { sql: TWO, steps: [{ run: { ...enter, delivered: { ask: 'run-ask' } } }] },
  { sql: TWO, steps: [{ failed: { run: 'run-ask', reason: 'The terminal closed.' } }, { run: { ...enter, delivered: { ask: 'run-ask', gone: 'run-gone' } } }] },
  // The task was deleted since the caller read it.
  { sql: ['PRAGMA foreign_keys = OFF', ...TWO], steps: [{ sql: 'DELETE FROM tasks' }, { run: enter }, { again: { row: 'tell' } }] },
];

const HELD: Story[] = [
  // The user switched them off after the caller read the task.
  { sql: TWO, steps: [{ sql: OFF }, { run: enter }] },
  { sql: [...TWO, OFF], steps: [{ sql: 'UPDATE tasks SET automations_disabled = 0' }, { run: enter }] },
  { sql: [...TWO, OFF], steps: [{ run: { ...enter, delivered: { ask: 'run-ask' } } }, { run: { ...enter, onlyIds: ['none'] } }] },
  {
    sql: [...TWO, OFF],
    steps: [
      { failed: { run: 'run-ask', reason: 'The terminal closed.' } }, { failed: { run: 'run-other', reason: 'Not this one.' } },
      { run: { ...enter, delivered: { ask: 'run-ask' } } },
    ],
  },
  // Running a row again is not held.
  { sql: [...TWO, OFF], steps: [{ again: { row: 'tell' } }] },
];

const CHECKS: Story[] = [
  { sql: CONDITIONS, conditions: { answers: { 'if-ready': YES, 'if-asked': NO } }, steps: [{ run: enter }] },
  { sql: CONDITIONS, conditions: { gap: { reason: 'Nobody can say.', cause: 'unavailable' } }, steps: [{ run: enter }] },
  { sql: CONDITIONS, conditions: { gap: { reason: 'It took too long.', cause: 'failed', callId: 'call-9' } }, steps: [{ run: enter }, { check: { column: EXECUTING, trigger: 'enter', rows: ['if-ready'], from: PLANNING, to: EXECUTING } }] },
  // A caller that asked them itself is not asked for, also when it has no answer for one.
  { sql: CONDITIONS, steps: [{ run: { ...enter, answers: { 'if-ready': YES } } }, { run: { ...enter, answers: {} } }] },
  { sql: CONDITIONS.map(atEnd), conditions: { answers: { 'if-ready': YES, 'if-asked': YES } }, steps: [{ run: { column: EXECUTING, trigger: 'turn_end', from: PLANNING, reply: 'All done.' } }] },
  { sql: CONDITIONS, conditions: { answers: { 'if-asked': { met: true, reason: null, callId: null } } }, steps: [{ again: { row: 'if-asked' } }] },
  {
    sql: [automation('if-over', 0, { swimlane_id: DONE, condition: '{{worktreePath}} is empty' }), automation('plain', 1, { swimlane_id: DONE })],
    conditions: { answers: { 'if-over': NO } },
    steps: [{ check: { column: DONE, trigger: 'enter', rows: ['if-over', 'plain'], to: DONE } }, { check: { column: DONE, trigger: 'exit', rows: ['if-over'], from: DONE } }],
  },
];

const FIRST: Story[] = [
  { steps: [{ first: EXECUTING }] },
  { sql: TWO, steps: [{ first: EXECUTING }, { first: PLANNING }] },
  { sql: [automation('ask', 0, { type: 'send_message' }), automation('tell', 1)], steps: [{ first: EXECUTING }, { sql: "UPDATE column_automations SET enabled = 0 WHERE id = 'ask'" }, { first: EXECUTING }] },
  { sql: [automation('start', 0, { type: 'spawn_agent' }), automation('ask', 1, { type: 'send_message' })], steps: [{ first: EXECUTING }] },
  { sql: [automation('bye', 0, { trigger: 'exit' })], steps: [{ first: EXECUTING }, { first: id(99) }] },
];

const recorded = (stories: Story[]) => ({ call: tell, inputs: stories.map((story) => [story]), files: {}, platform: 'linux', now: NOW });

export const recordings = {
  'automation-groups': recorded(GROUPS),
  'automations-that-are-off': recorded(HELD),
  'automation-conditions': recorded(CHECKS),
  'agent-starts-first': recorded(FIRST),
};
