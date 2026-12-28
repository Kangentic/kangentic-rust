// What is read of a turn, who asked for it, whether the task stopped, and the message that follows a move.
import Database from 'better-sqlite3';
import * as abandoned from '../../../../../src/main/automations/turn-end/abandoned-turns';
import * as delivery from '../../../../../src/main/automations/turn-end/agent-message-delivery';
import * as carriedTurns from '../../../../../src/main/automations/turn-end/carried-owner-turn';
import { judgeColumnStop } from '../../../../../src/main/automations/turn-end/column-stop';
import { deliverMessageAfterMove, deliverMessageToSession } from '../../../../../src/main/automations/turn-end/deliver-message';
import * as reader from '../../../../../src/main/automations/turn-end/final-reply-reader';
import { moveTaskFromRow } from '../../../../../src/main/automations/turn-end/move-from-row';
import { ownerTurnReporter, turnStartedByOwner } from '../../../../../src/main/automations/turn-end/owner-turn';
import { isOwnersCall } from '../../../../../src/main/automations/turn-end/owners-call';
import * as recaps from '../../../../../src/main/automations/turn-end/recap-turns';
import * as passes from '../../../../../src/main/automations/turn-end/turn-end-passes';
import * as typed from '../../../../../src/main/automations/turn-end/typed-message-ledger';
import { getOpenProjectDb, projectDbs } from '../../../../../src/main/db/database';
import { AutomationRunRepository } from '../../../../../src/main/db/repositories/automation-run-repository';
import { SessionRepository, type CarriedOwnerTurn } from '../../../../../src/main/db/repositories/session-repository';
import { SwimlaneRepository } from '../../../../../src/main/db/repositories/swimlane-repository';
import { TaskRepository } from '../../../../../src/main/db/repositories/task-repository';
import { heldMessagesReporter, onHeldPasteEntered, resetHeldMessagesForTests } from '../../../../../src/main/held-messages/held-messages';
import { retrievalClient, RetrievalUnavailableError } from '../../../../../src/main/retrieval/retrieval-client';
import type { UserMessageRead } from '../../../../../src/shared/automations/final-line-match';
import type { ColumnAutomation } from '../../../../../src/shared/types';
import { contextOf, RECORD, terminal, type GivenSession } from './messages';
import { database, mapOf, RAN, reports, type Reply } from './runs';
import { scenarios, type Call, type Log, type Methods } from './steps';
import { column, row } from './values';

/** An answer of the reader of conversations. `gone`: it is not there now. */
interface ReaderReply extends Reply { gone?: boolean }

interface Anchor { agentSessionId: string; byteOffset: number; opensConversation?: boolean }

export interface World {
  replies?: Record<string, ReaderReply[]>;
  sessions?: Record<string, GivenSession & { anchor?: Anchor }>;
  sql?: string[];
}

interface Turn { sessionId: string; agentSessionId?: string | null; transcriptAnchor?: Anchor | null }

/** The reader of conversations, made up. */
export function transcripts(world: World, ask: (part: string, values: unknown[]) => Promise<unknown>) {
  const kept: Record<string, ReaderReply[]> = structuredClone(world.replies ?? {});
  Object.assign(retrievalClient, {
    call: async (method: string, params: { facts: object; since: unknown }, options: { timeoutMs: number }) => {
      const part = method === 'transcript.finalReply' ? 'reply' : 'user';
      const reply = kept[part]?.shift();
      try {
        return await ask(part, [params.facts, params.since, options.timeoutMs]);
      } catch (error) {
        if (!reply?.gone) throw error;
        throw new RetrievalUnavailableError((error as Error).message);
      }
    },
  });
}

/** Ends what the app before this one listened to. */
let stopHearing: () => void = () => {};

function app(world: World, log: Log): Methods {
  const made = terminal(world, log);
  const { ask, sessions } = made;
  const manager = made.context.sessionManager;
  const context = contextOf(made.context);
  Object.assign(manager, { currentTurnAnchor: (id: string) => sessions[id] && (world.sessions?.[id]?.anchor ?? null) });
  const db = database(world.sql);
  projectDbs.clear();
  projectDbs.set('project', db);
  projectDbs.set('nowhere', new Database(':memory:'));
  resetHeldMessagesForTests();
  for (const kept of [delivery.pasteChains, passes.groupControllers, passes.followUps, passes.messageDeliveryControllers]) kept.clear();
  typed.resetTypedMessageLedgerForTest();
  recaps.resetRecapSessionsForTests();
  abandoned.resetAbandonedTurnsForTests();
  transcripts(world, ask);
  reports(log, ownerTurnReporter, 'owner_turn');
  reports(log, heldMessagesReporter, 'held_messages');
  stopHearing();
  stopHearing = onHeldPasteEntered((sessionId, rowIds) => log(['entered', sessionId, rowIds]));
  // The original gives these reports no tags.
  Object.assign(carriedTurns.carriedOwnerTurnReporter, { report: (error: Error) => { log(['report', 'carried_owner_turn', error.name, error.message, {}, {}]); return true; } });
  const records = () => new SessionRepository(db);
  const open = (projectId: string) => getOpenProjectDb(projectId);
  const controllers: AbortController[] = [];
  return {
    ...made.methods,
    sql: (statement: string) => { db.exec(statement); },
    // What the app typed itself.
    observe: (isOn: boolean) => { typed.onKangenticText(isOn ? { given: (...said) => { log(['given', ...said]); }, notDelivered: (...said) => { log(['not-delivered', ...said]); } } : null); },
    typed: (sessionId: string, text: string) => typed.recordKangenticTyped(manager, sessionId, text),
    'typed-failed': (sessionId: string, text: string) => typed.recordKangenticTypedFailed(manager, sessionId, text),
    'typed-in-project': (projectId: string, sessionId: string, text: string) => typed.recordKangenticTypedInProject(projectId, sessionId, text),
    owners: (sessionId: string, projectId: string, messages: string[]) => {
      const isOwners = typed.ownersMessageCheck(manager.getSession(sessionId)!, open(projectId));
      return isOwners && messages.map(isOwners);
    },
    person: (projectId: string, sessionId: string, messages: string[] | null, interruptedAfter: number | null, earlier: string[]) =>
      typed.personMessagesInTurn(open(projectId), sessionId, messages && { messages, ...(interruptedAfter === null ? {} : { interruptedAfter }) }, earlier),
    'forget-typed': (sessionId: string) => typed.forgetTypedMessageSession(sessionId),
    // What was said in a turn.
    'final-reply': (turn: Turn) => reader.tryReadSessionFinalReply(turn, records()),
    'user-messages': (turn: Turn, earlier: string[] = []) => reader.readUserMessagesInTurn(turn, records(), db, 3_000, earlier),
    'reports-user': (sessionId: string) => reader.sessionReportsUserMessages(sessionId, records()),
    'by-owner': (sessionId: string) => turnStartedByOwner(manager, sessionId),
    'owners-call': (sessionId: string | null) => isOwnersCall(manager, sessionId ?? undefined),
    // A turn that a restart cut off.
    'open-turn': (projectId: string, sessionId: string, anchor: Anchor | null, turnStartedAt: number | null) => carriedTurns.recordOpenTurn({ sessionId, taskId: 'task', projectId, anchor, turnStartedAt }),
    carry: (from: string, to: string) => carriedTurns.carryInterruptedTurn(records(), from, to),
    'take-carried': (sessionId: string) => carriedTurns.takeCarriedOwnerTurn(records(), sessionId),
    'user-with-carried': (turn: Turn, carried: CarriedOwnerTurn | null, visitStartedAt: string | null) => carriedTurns.readUserMessagesWithCarriedTurn(turn, records(), db, carried, visitStartedAt),
    'turn-rows': () => db.prepare('SELECT id, open_turn, carried_owner_turn FROM sessions ORDER BY rowid').all(),
    // Whether the task stopped. It is current for so many questions.
    stop: (rows: ColumnAutomation[], visitStartedAt: string | null, currentFor = 99) => {
      let asked = 0;
      return judgeColumnStop({
        taskId: 'task', swimlaneId: RAN, rows, runs: new AutomationRunRepository(db), visitStartedAt,
        readReply: async () => (await ask('stop-reply', []) as string | undefined) ?? null,
        readUserMessage: async () => (await ask('stop-user', []) as UserMessageRead | undefined) ?? { readable: false },
        check: async (conditionRows, askNeedsAPerson) => {
          const answer = await ask('stop-check', [conditionRows.map(({ id }) => id), askNeedsAPerson]) as { ok: boolean; answers?: Record<string, never> };
          return { ...answer, answers: mapOf(answer.answers) } as never;
        },
        stillCurrent: () => { asked += 1; return asked <= currentFor; },
      });
    },
    runs: () => db.prepare('SELECT id, automation_id, automation_name, type, swimlane_id, trigger, status, detail, attempts, background_call_id, started_at, finished_at FROM automation_runs ORDER BY rowid').all(),
    // A move that a row asks for. The original's move itself is another task's, so only what is refused before it is here.
    move: (request: object, fromColumn: string = RAN) => moveTaskFromRow(context, {
      projectId: 'project', projectPath: '/repo', task: { ...new TaskRepository(db).getById('task')!, swimlane_id: fromColumn }, fromColumn: new SwimlaneRepository(db).getById(fromColumn) ?? column(fromColumn, 0, { name: 'Gone' }),
      move: { column: null, message: null, reason: 'Why', runId: 'run', ...request }, fromTurnEndGroup: true,
    }),
    follow: (columnName: string, message: string, runId: string | null, projectId = 'project') => { void deliverMessageAfterMove(context, projectId, 'task', columnName, message, runId ?? undefined); },
    'to-session': (message: string, options: object = {}) => {
      const controller = new AbortController();
      controllers.push(controller);
      return deliverMessageToSession(context, { taskId: 'task', sessionId: 'session', message, mode: 'immediate', verifier: null, signal: controller.signal, ...options });
    },
    abort: (index: number) => controllers[index].abort(),
    supersede: () => passes.supersedeTurnEndWork('task'),
    'take-message': () => {
      const taken = passes.takeMoveFollowUpMessage('task');
      taken?.report({ kind: 'sent-by-recovery' });
      return taken?.message;
    },
    pending: () => [passes.hasMoveFollowUp('task'), passes.hasPendingMessageDelivery('task')],
    held: () => db.prepare('SELECT id, session_id, message, status FROM session_messages_sent ORDER BY rowid').all(),
  };
}

const SESSION = (changes: Record<string, string | null> = {}) => RECORD({ id: 'session', status: 'running', ...changes });
const OTHER = (id: string, changes: Record<string, string | null> = {}) => RECORD({ id, status: 'exited', ...changes });
const EMOJI = '\u{1f600}';

const typedMessages: Array<[World, Call[]]> = [
  [{ sessions: { session: {}, terminal: { transient: true }, none: { task: '' }, design: { design: true }, unrecorded: {} }, sql: [SESSION()] }, [
    ['typed', 'session', 'Before'], ['observe', true], ['typed', 'session', '  '], ['typed', 'session', 'Go on\r\nwith  it '], ['typed', 'terminal', '/go'], ['typed', 'none', 'Hi'], ['typed', 'design', 'Draw'], ['typed', 'gone', 'Hi'], ['typed', 'unrecorded', 'Hi'],
    ['owners', 'session', 'project', ['Before', 'Go on with it', 'go on with it', ' ', 'Mine', EMOJI]], ['owners', 'session', 'closed', ['Mine']], ['owners', 'terminal', 'project', ['/go', '/go now']], ['owners', 'design', 'project', ['Mine']], ['owners', 'unrecorded', 'project', ['Mine']], ['owners', 'none', 'project', ['Hi']],
    ['typed-failed', 'session', 'Go on'], ['typed-failed', 'session', ' '], ['typed-failed', 'terminal', 'Go on'], ['typed-failed', 'none', 'Go on'], ['typed-failed', 'gone', 'Go on'], ['typed-failed', 'design', 'Go on'],
    ['person', 'project', 'session', ['Before', 'Mine', 'Go on with it', 'Mine too', ' '], null, []], ['person', 'project', 'session', ['Before', 'Mine', 'Mine too'], 2, []], ['person', 'project', 'session', ['Before', 'Mine'], 0, []], ['person', 'project', 'session', null, null, []], ['person', 'closed', 'session', ['Mine'], null, []],
    ['person', 'project', 'unrecorded', ['Mine'], null, []], ['person', 'project', 'session', ['Mine'], null, ['unrecorded']], ['person', 'project', 'session', ['Mine'], null, ['missing']], ['person', 'nowhere', 'session', ['Mine'], null, []],
    ['forget-typed', 'unrecorded'], ['forget-typed', 'terminal'], ['owners', 'terminal', 'project', ['/go']], ['person', 'project', 'unrecorded', ['Mine'], null, []], ['observe', false], ['typed-failed', 'session', 'Go on'], ['typed', 'session', 'Later'],
  ]],
  [{ sessions: { session: {} }, sql: [SESSION(), OTHER('earlier')] }, [
    ['observe', true], ['typed-in-project', 'closed', 'session', 'One'], ['typed-in-project', 'nowhere', 'earlier', 'One'], ['typed-in-project', 'project', 'session', ''], ['person', 'project', 'session', ['Mine'], null, []], ['forget-typed', 'session'], ['forget-typed', 'earlier'],
    ['typed-in-project', 'project', 'session', 'One'], ['typed-in-project', 'project', 'earlier', 'Two'], ['person', 'project', 'session', ['One', 'Two', 'Mine'], null, ['earlier']], ['person', 'project', 'session', ['One', 'Two', 'Mine'], 2, ['earlier']],
  ]],
  // What could not be written down leaves the whole session in doubt.
  [{ sessions: { session: {} }, sql: [SESSION(), OTHER('earlier')] }, [['person', 'project', 'session', ['Mine'], null, ['earlier']], ['typed-in-project', 'nowhere', 'earlier', 'One'], ['person', 'project', 'session', ['Mine'], null, ['earlier']], ['person', 'project', 'session', ['Mine'], null, []]]],
];

const ANCHOR: Anchor = { agentSessionId: 'conversation', byteOffset: 1_200 };
const TURN: Turn = { sessionId: 'session', agentSessionId: 'late', transcriptAnchor: ANCHOR };
const reply = (text: string) => ({ value: { text, uuid: 'u', ts: 5 } });
const user = (messages: string[], interruptedAfter?: number) => ({ value: { messages, interruptedAfter } });
const reads: Array<[World, Call[]]> = [
  [{ sql: [SESSION({ transcript_path: '/t.jsonl', cli_target: JSON.stringify({ kind: 'wsl', distro: 'Ubuntu', user: 'dev', homePath: '/home/dev' }) })], replies: { reply: [reply('Done'), {}, { fails: 'broken' }, { fails: 'not there', gone: true }, reply('Again'), { fails: 'not there', gone: true }, { fails: 'still not', gone: true }] } }, [
    ['final-reply', TURN], ['final-reply', { sessionId: 'session' }], ['final-reply', TURN], ['final-reply', TURN], ['tick', 1_499], ['tick', 1], ['final-reply', TURN], ['tick', 1_500], ['final-reply', { sessionId: 'missing', agentSessionId: 'late' }],
  ]],
  [{ sql: [SESSION({ agent_session_id: null })], replies: { reply: [reply('Done')] } }, [['final-reply', TURN], ['final-reply', { sessionId: 'session', agentSessionId: null }], ['final-reply', { sessionId: 'session', agentSessionId: '' }]]],
  [{ sessions: { session: {} }, sql: [SESSION(), OTHER('earlier')], replies: { user: [user(['Go', 'Mine']), {}, user(['Go', 'Mine', 'More'], 2), { fails: 'broken' }, { fails: 'not there', gone: true }, user(['Go'])] } }, [
    ['typed', 'session', 'Go'], ['user-messages', { ...TURN, transcriptAnchor: null }], ['user-messages', { sessionId: 'session' }], ['user-messages', TURN], ['user-messages', TURN], ['user-messages', TURN, ['earlier']], ['user-messages', TURN], ['user-messages', TURN], ['tick', 1_500], ['user-messages', { ...TURN, sessionId: 'missing' }],
  ]],
  [{ sql: [SESSION(), OTHER('script', { session_type: 'run_script' }), OTHER('aider', { session_type: 'aider_agent' }), OTHER('codex', { session_type: 'codex_agent' })] }, [['reports-user', 'session'], ['reports-user', 'script'], ['reports-user', 'aider'], ['reports-user', 'codex'], ['reports-user', 'missing']]],
  // Who asked for it.
  [{ sessions: { session: { anchor: ANCHOR }, terminal: { transient: true }, idle: {}, late: { anchor: ANCHOR } }, sql: [SESSION()], replies: { user: [user(['Mine']), user([]), {}, { after: 2_000, value: { messages: ['Mine'] } }, { after: 1_999, value: { messages: ['Mine'] } }] } }, [
    ['by-owner', 'gone'], ['by-owner', 'idle'], ['by-owner', 'session'], ['by-owner', 'session'], ['by-owner', 'session'], ['by-owner', 'session'], ['tick', 2_000], ['by-owner', 'session'], ['tick', 1_999], ['by-owner', 'late'],
    ['owners-call', null], ['owners-call', ''], ['owners-call', 'terminal'], ['owners-call', 'gone'], ['owners-call', 'idle'],
  ]],
  [{ sessions: { session: { anchor: ANCHOR } }, sql: [SESSION()], replies: { user: [user(['Mine']), user([]), {}, user(['Go'])] } }, [['owners-call', 'session'], ['owners-call', 'session'], ['owners-call', 'session'], ['typed', 'session', 'Go'], ['owners-call', 'session']]],
  // A column with its own conversation, beside the task's main one.
  [{ sql: [SESSION({ agent_session_id: 'of-the-column', started_at: 'a' }), OTHER('main', { agent_session_id: 'of-the-task', status: 'suspended', started_at: 'b' })], replies: { reply: [reply('Done')] } }, [['final-reply', TURN]]],
];

const T = Date.parse('2026-12-23T08:00:00.000Z');
const CARRIED: CarriedOwnerTurn = { agentSessionId: 'conversation', byteOffset: 40, startedAt: '2026-12-23T08:00:00.000Z', recordIds: ['earlier'] };
const restarts: Array<[World, Call[]]> = [
  [{ sql: [SESSION(), OTHER('earlier'), OTHER('first')] }, [
    ['open-turn', 'project', 'first', ANCHOR, T], ['turn-rows'], ['open-turn', 'project', 'first', ANCHOR, null], ['open-turn', 'project', 'first', null, T], ['turn-rows'], ['open-turn', 'closed', 'first', ANCHOR, T], ['open-turn', 'nowhere', 'first', ANCHOR, T], ['open-turn', 'project', 'first', ANCHOR, 9e15],
    ['open-turn', 'project', 'first', { ...ANCHOR, byteOffset: 0, opensConversation: true }, T], ['carry', 'first', 'earlier'], ['turn-rows'], ['carry', 'earlier', 'session'], ['carry', 'earlier', 'session'], ['carry', 'missing', 'session'], ['turn-rows'], ['take-carried', 'session'], ['take-carried', 'session'], ['take-carried', 'missing'],
    ['open-turn', 'project', 'session', ANCHOR, T], ['carry', 'session', 'missing'], ['carry', 'session', 'first'], ['take-carried', 'first'],
  ]],
  [{ sql: [SESSION(), OTHER('earlier', { open_turn: JSON.stringify(CARRIED) }), "CREATE TRIGGER no BEFORE UPDATE ON sessions BEGIN SELECT RAISE(ABORT, 'no room'); END"] }, [['open-turn', 'project', 'session', ANCHOR, T], ['carry', 'earlier', 'session'], ['take-carried', 'session']]],
  [{ sql: [SESSION({ carried_owner_turn: JSON.stringify(CARRIED) }), "CREATE TRIGGER no BEFORE UPDATE ON sessions BEGIN SELECT RAISE(ABORT, 'no room'); END"] }, [['take-carried', 'session']]],
  [{ sessions: { session: {} }, sql: [SESSION(), OTHER('earlier')], replies: { user: [user(['Mine']), user(['Mine']), user([]), user(['Before', 'Typed'], 1), user([]), {}, user([]), user([]), {}, user([]), user(['Before'])] } }, [
    ['typed-in-project', 'project', 'earlier', 'Typed'], ['user-with-carried', TURN, null, null], ['user-with-carried', TURN, CARRIED, null], ['user-with-carried', TURN, CARRIED, null], ['user-with-carried', TURN, CARRIED, null], ['user-with-carried', TURN, CARRIED, '2026-12-23T08:00:00.001Z'], ['user-with-carried', TURN, { ...CARRIED, agentSessionId: 'other' }, null],
    ['user-with-carried', TURN, CARRIED, null], ['user-with-carried', TURN, { ...CARRIED, byteOffset: 0, opensConversation: true }, '2026-12-23T08:00:00.000Z'],
  ]],
  [{ sessions: { session: {} }, sql: [SESSION(), OTHER('earlier')], replies: { user: [user(['Mine'])] } }, [['sql', 'DROP TABLE sessions'], ['user-with-carried', TURN, CARRIED, null]]],
];

/** So many runs of the row. */
const ran = (id: string, count = 1) => Array.from({ length: count }, (_none, index) => `INSERT INTO automation_runs (id, automation_id, automation_name, type, task_id, swimlane_id, trigger, status, started_at) VALUES ('${id}-${index}', '${id}', 'Row', 'move_to_column', 'task', '${RAN}', 'turn_end', 'succeeded', '2026-12-23T08:00:00.000Z')`);
const move = (id: string, changes: Partial<ColumnAutomation> = {}) => row({ id, name: `Row ${id}`, type: 'move_to_column', trigger: 'turn_end', config: { targetColumn: 'Done' }, max_runs: 1, ...changes });
const answered = (answers: Record<string, { met: boolean; reason: string | null; callId?: string }>) => ({ value: { ok: true, answers, callId: 'call' } });
const says = (text: string) => ({ value: text });
const PERSON = 'column-stop-check';
const stops: Array<[World, Call[]]> = [
  // A row that may not run again.
  [{ sql: ran('a'), replies: { 'stop-reply': [says('Done')] } }, [['stop', [row({ id: 'b', max_runs: 0 }), move('c', { max_runs: 2 }), move('a')], null], ['runs'], ['stop', [move('a')], null], ['stop', [move('a')], '2026-12-23T09:30:00.000Z']]],
  [{ sql: ran('a', 3), replies: { 'stop-reply': [says('Not yet\n\nAll good.'), says('Done')], 'stop-check': [answered({ [PERSON]: { met: false, reason: null } })] } }, [['stop', [move('a', { max_runs: 3, final_line: 'Done' })], null], ['stop', [move('a', { max_runs: 3, final_line: 'Done' })], null], ['runs']]],
  [{ sql: ran('a'), replies: { 'stop-reply': [says('x'), says('x'), {}], 'stop-user': [{ value: { readable: true, messages: ['Ship it'] } }, {}, { value: { readable: true, messages: ['No'] } }], 'stop-check': [{ value: { ok: false, cause: 'failed', reason: 'No' } }] } }, [
    ['stop', [move('a', { final_line: 'other', text_match_source: 'user' })], null, 2], ['stop', [move('a', { final_line: 'Ship it', text_match_source: 'user' })], null], ['stop', [move('a', { final_line: 'Ship it', text_match_source: 'user' })], null], ['runs'],
  ]],
  [{ sql: [...ran('a'), ...ran('b')], replies: { 'stop-reply': [says('Ready'), says('Ready')], 'stop-check': [answered({ a: { met: false, reason: null }, b: { met: true, reason: 'Yes' }, [PERSON]: { met: true, reason: 'x' } })] } }, [['stop', [move('a', { condition: 'Is it?' }), move('b', { condition: 'Is it?', final_line: 'Ready' }), move('a', { condition: 'Is it?', final_line: 'Other' })], null], ['runs']]],
  [{ sql: ran('a'), replies: { 'stop-check': [answered({ a: { met: false, reason: null } })] } }, [['stop', [move('a', { condition: 'Is it?' })], null], ['runs']]],
  // What the agent said.
  [{ replies: { 'stop-reply': [says('Needs owner: which one?'), says('Needs owner: this one?'), says('On it.'), says('Needs owner:'), says('  '), {}], 'stop-check': [answered({ [PERSON]: { met: false, reason: 'It goes on', callId: 'own' } })] } }, [['stop', [], null], ['stop', [], null], ['stop', [], null], ['stop', [], null], ['stop', [], null], ['stop', [], null], ['runs']]],
  [{ replies: { 'stop-reply': Array.from({ length: 7 }, () => says('Hm.')), 'stop-check': [answered({ [PERSON]: { met: true, reason: null } }), answered({ [PERSON]: { met: true, reason: 'Again' } }), answered({}), { value: { ok: false, cause: 'failed', reason: 'No' } }, { value: { ok: false, cause: 'stopped', reason: 'No' } }, { value: { ok: false, cause: 'unavailable', reason: 'No' } }, { value: { ok: false, cause: 'unavailable', reason: 'No' } }] } }, [...Array.from({ length: 7 }, (): Call => ['stop', [], null]), ['runs']]],
  // It went on meanwhile.
  [{ sql: ran('a'), replies: { 'stop-reply': [says('Needs owner: a'), says('Needs owner: a'), says('Hm.')], 'stop-check': [answered({ [PERSON]: { met: true, reason: null } })] } }, [['stop', [move('a')], null, 0], ['stop', [move('a')], null, 1], ['stop', [move('a')], null, 2], ['stop', [], null, 3], ['runs']]],
  [{ replies: { 'stop-reply': [{ fails: 'No reply' }] } }, [['stop', [], null]]],
  // It had stopped, and says nothing now.
  [{ sql: ran('a'), replies: { 'stop-reply': [says('Hm.'), {}], 'stop-check': [answered({ [PERSON]: { met: true, reason: null } }), answered({ a: { met: false, reason: null } })] } }, [['stop', [], null], ['stop', [move('a', { condition: 'Is it?' })], null], ['runs']]],
];

const run = "INSERT INTO automation_runs (id, automation_id, automation_name, type, task_id, swimlane_id, trigger, status, detail, started_at) VALUES ('run', 'row', 'Row', 'move_to_column', 'task', 'c', 'turn_end', 'succeeded', 'Moved', 't')";
const agent = (changes: Record<string, unknown> = {}) => ({ session: { ...changes } });
const FOLLOW: Call = ['follow', 'Testing', 'Look at\nthis', 'run'];
const SETTLED: Call = ['tick', 3_000];
const WHAT: Call[] = [['runs'], ['held']];
const follows: Array<[World, Call[]]> = [
  // Refused moves.
  [{ sql: [run] }, [['move', {}, 'gone'], ['move', { column: 'Nowhere' }], ['move', { column: 'To Do' }]]],
  [{ sql: [run, "DELETE FROM automation_runs", "UPDATE tasks SET swimlane_id = (SELECT id FROM swimlanes WHERE role = 'done')"] }, [['move', {}]]],
  // The message.
  [{ sql: [run] }, [FOLLOW, ['pending'], ['tick', 2_999], ['pending'], ['tick', 1], ['pending'], ...WHAT]],
  [{ sql: [run], sessions: agent({ writable: false }) }, [FOLLOW, SETTLED, ...WHAT]],
  [{ sql: [run], sessions: agent() }, [FOLLOW, SETTLED, ['tick', 1_500], ['pending'], ['tick', 1_500], ['pending'], ...WHAT]],
  [{ sql: [run], sessions: agent() }, [['follow', 'Testing', 'Look', null], SETTLED, ['tick', 1_500], ['tick', 1_500], ['keys-done', 0, 'confirmed'], ...WHAT]],
  [{ sql: [run], sessions: agent({ activity: 'thinking' }) }, [FOLLOW, SETTLED, ['take-message'], ['pending'], ['take-message'], ...WHAT]],
  [{ sql: [run], sessions: agent({ activity: 'thinking' }) }, [FOLLOW, SETTLED, ['supersede'], ['pending'], ...WHAT]],
  [{ sql: [run], sessions: agent() }, [FOLLOW, ['tick', 1_000], ['supersede'], ['tick', 2_000], ...WHAT]],
  [{ sql: [run], sessions: agent({ activity: 'thinking' }) }, [FOLLOW, SETTLED, ['emit', 'exit', 'session'], ...WHAT]],
  [{ sql: [run], sessions: agent({ activity: 'thinking' }) }, [FOLLOW, SETTLED, ['tick', 3_600_000], ...WHAT]],
  [{ sql: [run], sessions: agent(), replies: { paste: [{ heeds: true }] } }, [FOLLOW, SETTLED, ['tick', 1_500], ['tick', 1_500], ['take-message'], ['pending'], ['supersede'], ...WHAT]],
  [{ sql: [run], sessions: agent(), replies: { paste: [{ fails: 'It broke' }] } }, [FOLLOW, SETTLED, ['tick', 1_500], ['tick', 1_500], ...WHAT]],
  [{ sql: [run], sessions: agent(), replies: { paste: [{ fails: 'slow', code: 'timeout', detail: 'The paste did not finish in time.' } as never] } }, [FOLLOW, SETTLED, ['tick', 1_500], ['tick', 1_500], ...WHAT]],
  [{ sql: [run], sessions: agent(), replies: { paste: [{ after: 10, fails: 'It broke' }] } }, [FOLLOW, SETTLED, ['tick', 1_500], ['tick', 1_500], ['session', 'session', { status: 'gone' }], ['tick', 10], ...WHAT]],
  [{ sql: [run] }, [FOLLOW, ['sql', "DELETE FROM automation_runs; DELETE FROM tasks"], SETTLED, ['runs']]],
  [{ sql: [run, "UPDATE tasks SET swimlane_id = (SELECT id FROM swimlanes WHERE role = 'done')"] }, [FOLLOW, SETTLED, ...WHAT]],
  [{ sql: [run] }, [['follow', 'Testing', 'Look', 'run', 'nowhere'], SETTLED, ...WHAT]],
  [{ sql: [run], sessions: agent() }, [FOLLOW, ['follow', 'Review', 'Look\nagain', null], SETTLED, ['tick', 1_500], ['tick', 1_500], ...WHAT]],
  // Another agent took over while the paste failed.
  [{ sql: [run], sessions: agent(), replies: { paste: [{ after: 10, fails: 'It broke' }] } }, [FOLLOW, SETTLED, ['tick', 1_500], ['tick', 1_500], ['session', 'session', { status: 'gone' }], ['session', 'other', {}], ['tick', 10], ...WHAT, ['tick', 1_500], ...WHAT]],
  // A terminal that is never quiet.
  [{ sql: [run], sessions: agent() }, [FOLLOW, SETTLED, ...Array.from({ length: 121 }, (): Call[] => [['tick', 1_000], ['output', 'session']]).flat(), ['tick', 1_500], ...WHAT]],
  // To an agent in its turn.
  [{ sessions: agent({ activity: 'thinking', background: true }) }, [['to-session', 'a\nb', { acceptHeld: true, idleWithoutQuietMs: 3_000 }], ['tick', 1_500], ['to-session', 'a\nb'], ['tick', 1_500], ['abort', 1]]],
];

const read = (messages: string[]): UserMessageRead => ({ readable: true, messages });

export default {
  'typed-messages': { ...scenarios(app, typedMessages), platform: 'linux' },
  'turn-reads': { ...scenarios(app, reads), platform: 'linux' },
  'carried-turns': { ...scenarios(app, restarts), platform: 'linux' },
  'column-stops': { ...scenarios(app, stops), platform: 'linux' },
  'move-follow-ups': { ...scenarios(app, follows), platform: 'linux' },
  'reads-carried-turn': {
    call: (ownRead: UserMessageRead, carried: CarriedOwnerTurn, visitStartedAt: string | null, recordAgentSessionId: string | null) => carriedTurns.readsCarriedTurn({ ownRead, carried, visitStartedAt, recordAgentSessionId }),
    inputs: [
      [read([]), CARRIED, null, 'conversation'], [read(['Mine']), CARRIED, null, 'conversation'], [{ readable: false }, CARRIED, null, 'conversation'], [read([]), CARRIED, null, null], [read([]), CARRIED, null, 'other'],
      [read([]), CARRIED, '2026-12-23T08:00:00.000Z', 'conversation'], [read([]), CARRIED, '2026-12-23T08:00:00.001Z', 'conversation'], [read([]), CARRIED, 'never', 'conversation'], [read([]), { ...CARRIED, startedAt: 'never' }, '2026-12-23T08:00:00.000Z', 'conversation'],
    ],
  },
};
