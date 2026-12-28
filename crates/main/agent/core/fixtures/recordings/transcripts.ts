/**
 * Conversations as the original reads them, joins them and pages through them. Each scenario is a list of steps on
 * one project: some change its database, its files or the clock, and the others ask. Every answer is recorded, with
 * what was asked of the agent's adapter for it.
 *
 * The adapters are made up, so that each lacks something else. They read Claude's format with Claude's own parser.
 */
import { mock } from 'node:test';
import Database from 'better-sqlite3';
import { parseClaudeTranscript, parseClaudeTranscriptWindow, readClaudeTranscriptPage, resetIncrementalParseStateForTests } from '../../../../../../src/main/agent/adapters/claude/transcript-parser';
import { readClaudeQueuedUserMessages } from '../../../../../../src/main/agent/adapters/claude/queued-user-messages';
import type { AgentAdapter, TranscriptPageReadRequest } from '../../../../../../src/main/agent/agent-adapter';
import { agentRegistry } from '../../../../../../src/main/agent/agent-registry';
import { readFinalReply, readLatestTurnMessages, readOwnerReplies, readTrail, readTurnUserMessages } from '../../../../../../src/main/agent/message-trail-read';
import type { CliPlace } from '../../../../../../src/main/agent/shared/cli-target';
import type { TranscriptAnchor } from '../../../../../../src/main/agent/shared/transcript-anchor';
import { setParseWindowBytesForTests } from '../../../../../../src/main/agent/shared/transcript-truncation';
import { clampSpan } from '../../../../../../src/main/agent/transcript-cache';
import { locateHistoryTurn, readHistoryPage, readHistoryTimeline, resetHistoryTimelinesForTests } from '../../../../../../src/main/agent/transcript-history';
import {
  entriesAtRevision, findTranscriptRecord, readSavedConversation, resetForTests, resolveSessionTranscript, resolveTaskTranscript, setStitchMemoBudgetForTests, stitchMemoBytesForTests, stitchMemoSizeForTests,
} from '../../../../../../src/main/agent/transcript-service';
import { runProjectMigrations } from '../../../../../../src/main/db/migrations/project-schema';
import type { TranscriptEntry } from '../../../../../../src/shared/types';
// The recorder puts the stand-in at the original's place, so this is the module the original gets as well.
import * as archive from '../../../../../../src/main/retrieval/archive/transcript-archive';
import type { Archived } from '../stand-ins/main/retrieval/archive/transcript-archive';

const { archives } = archive as unknown as typeof import('../stand-ins/main/retrieval/archive/transcript-archive');

const NOW = '2026-12-24T09:08:07.000Z';
type Step = [name: string, ...values: unknown[]];

interface Memory { files: Map<string, Buffer> }
const memory = () => (globalThis as unknown as { portRecordFiles: Memory }).portRecordFiles.files;
const openInMemory = async (file: string) => {
  const bytes = memory().get(file);
  if (!bytes) throw Object.assign(new Error(`ENOENT: no such file or directory, open '${file}'`), { code: 'ENOENT' });
  return {
    stat: async () => ({ size: bytes.length }),
    read: async (buffer: Buffer, offset: number, length: number, position: number) => ({ bytesRead: bytes.copy(buffer, offset, position, position + length) }),
    close: async () => undefined,
  };
};

const EPOCH = Date.UTC(2026, 8, 30, 12);
/** `count` turns, each a question and an answer. `minutes` is how far apart they are: it can go back, and 0 is no time at all. */
function turns(first: number, count: number, minutes = 1, padding = 8): string {
  let text = '';
  for (let turn = first; turn < first + count; turn += 1) {
    const stamp = minutes === 0 ? {} : { timestamp: new Date(EPOCH + turn * minutes * 60_000).toISOString() };
    text += `${JSON.stringify({ type: 'user', uuid: `user-${turn}`, ...stamp, message: { role: 'user', content: `question ${turn}` } })}\n`;
    text += `${JSON.stringify({ type: 'assistant', uuid: `assistant-${turn}`, ...stamp, message: { id: `message-${turn}`, model: 'claude-test', content: [{ type: 'text', text: `answer ${turn} ${'detail '.repeat(padding)}` }] } })}\n`;
  }
  return text;
}

/** `count` results of a tool, 200,000 characters each. */
const wide = (count: number) => Array.from({ length: count }, (_, index) => `{"type":"user","uuid":"w${index}","timestamp":"2026-09-30T12:01:00.000Z","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"mcp-1","content":"${'w'.repeat(200_000)}"}]}}\n`).join('');

/** Keys in the order of the alphabet, no missing members, and the length and the end of a long text. */
function shown(value: unknown): unknown {
  if (typeof value === 'string' && value.length > 300) return `${value.length}: ${value.slice(-60)}`;
  if (Array.isArray(value)) return value.map(shown);
  if (value === null || typeof value !== 'object') return value;
  const members = Object.entries(value).filter(([, member]) => member !== undefined);
  return Object.fromEntries(members.sort(([left], [right]) => (left < right ? -1 : 1)).map(([key, member]) => [key, shown(member)]));
}
/** A long list as its ids. */
const listed = (entries: TranscriptEntry[]) => (entries.length > 9 ? entries.map((entry) => entry.uuid).join(' ') : entries);

async function run(steps: Step[]): Promise<unknown[]> {
  const db = new Database(':memory:');
  runProjectMigrations(db);
  db.exec('PRAGMA foreign_keys = OFF');
  const advance = (milliseconds: number) => mock.timers.setTime(Date.now() + milliseconds);
  let asked: unknown[] = [];
  let [pageBytes, tick] = [900, 0];
  let shrinkTo: number | null = null;
  const pathOf = (id: string, reported: string | null | undefined) => reported ?? `/s/${id}.jsonl`;
  const ask = (name: string, id: string, place: CliPlace | null | undefined, reported: string | null | undefined, ...rest: unknown[]) => {
    asked.push([name, id, ...rest, ...(place ? [place.kind] : []), ...(reported ? [reported] : [])]);
    advance(tick);
  };
  const parseTranscript: AgentAdapter['parseTranscript'] = async (id, _cwd, place, reported) => {
    ask('parse', id, place, reported);
    const sourcePath = pathOf(id, reported);
    return { entries: memory().has(sourcePath) ? await parseClaudeTranscript(sourcePath) : [], sourcePath };
  };
  const locateSessionHistoryFile: AgentAdapter['locateSessionHistoryFile'] = async (id, _cwd, place, reported) => {
    ask('locate', id, place, reported);
    return memory().has(pathOf(id, reported)) ? pathOf(id, reported) : null;
  };
  const parseTranscriptWindow: AgentAdapter['parseTranscriptWindow'] = async (id, _cwd, start, bytes, carry, place, reported) => {
    ask('window', id, place, reported, start, bytes);
    if (shrinkTo !== null) memory().set(pathOf(id, reported), memory().get(pathOf(id, reported))!.subarray(0, shrinkTo));
    shrinkTo = null;
    return { ...(await parseClaudeTranscriptWindow(pathOf(id, reported), start, bytes, carry)), sourcePath: pathOf(id, reported) };
  };
  const readQueuedUserMessages: AgentAdapter['readQueuedUserMessages'] = async (id, _cwd, start, place, reported) => {
    ask('queued', id, place, reported, start);
    return readClaudeQueuedUserMessages(pathOf(id, reported), start);
  };
  const readTranscriptPage: AgentAdapter['readTranscriptPage'] = async (id: string, _cwd: string, request: TranscriptPageReadRequest, place?: CliPlace | null, reported?: string | null) => {
    ask('page', id, place, reported, request.direction, request.cursor ?? request.position ?? null, request.maxBytes, request.untilPosition ?? null, request.probe === true);
    return readClaudeTranscriptPage(pathOf(id, reported), { ...request, maxBytes: Math.min(request.maxBytes, pageBytes) });
  };
  const whole = { parseTranscript, locateSessionHistoryFile, parseTranscriptWindow, readQueuedUserMessages, readTranscriptPage };
  const agent = (name: string, members: object) => ({ name, sessionType: `${name}_agent`, displayName: `The ${name}`, ...members }) as unknown as AgentAdapter;
  const adapters = [
    agent('whole', whole),
    agent('untimed', { ...whole, transcriptHasTimestamps: false }),
    agent('plain', { parseTranscript, locateSessionHistoryFile }),
    agent('late', { ...whole, locateSessionHistoryFile: async (id: string) => { ask('locate', id, null, null); return pathOf(id, null); } }),
    agent('unqueued', { ...whole, readQueuedUserMessages: undefined }),
    agent('silent', { ...whole, readQueuedUserMessages: async (id: string, _cwd: string, start: number) => { ask('queued', id, null, null, start); return null; } }),
    agent('mute', { locateSessionHistoryFile }),
    agent('placed', { parseTranscript: async (...values: Parameters<NonNullable<typeof parseTranscript>>) => ({ ...(await parseTranscript(...values)), totalPosition: 77 }), locateSessionHistoryFile }),
    agent('broken', {
      parseTranscript: async (id: string) => { ask('parse', id, null, null); throw new Error('no such format'); },
      locateSessionHistoryFile,
      readTranscriptPage: async (id: string) => { ask('page', id, null, null); throw new Error('no such format'); },
    }),
  ];
  const facts = (name: string, more: object) => ({ sessionType: `${name}_agent`, agentSessionId: 'c1', cwd: '/work', ...more });
  const adapterOf = (name: string) => adapters.find((adapter) => adapter.name === name)!;
  let lastEntries: TranscriptEntry[] | undefined;

  const questions: Record<string, (...values: never[]) => unknown> = {
    find: (id: string) => {
      const found = findTranscriptRecord(db, id);
      return found && { title: found.title, id: found.record.id, sessionType: found.record.session_type, taskId: found.record.task_id, cwd: found.record.cwd };
    },
    session: async (id: string) => {
      const resolved = await resolveSessionTranscript(db, id);
      return resolved && { ...resolved, record: resolved.record.id, entries: listed(resolved.entries) };
    },
    task: async (anchor: string, fallback?: string) => {
      const resolved = await resolveTaskTranscript(db, anchor, fallback ?? undefined);
      if (!resolved) return null;
      const isSame = resolved.entries === lastEntries;
      lastEntries = resolved.entries;
      return { ...resolved, record: resolved.record.id, entries: isSame ? 'the same' : listed(resolved.entries) };
    },
    revision: (task: string, revision: number) => entriesAtRevision(task, revision)?.map((entry) => entry.uuid).join(' ') ?? null,
    held: () => [stitchMemoSizeForTests(), stitchMemoBytesForTests()],
    saved: async (id: string) => {
      const saved = await readSavedConversation(db, id);
      return saved && { ...saved, entries: listed(saved.entries) };
    },
    page: async (request: never) => {
      const page = await readHistoryPage(db, request);
      return page.status === 'ok' ? { ...page, entries: listed(page.entries) } : page;
    },
    /** Every page from the end to the start: where each begins, and what it holds. */
    walk: async (conversationId: string, from: string) => {
      const pages = [];
      for (let cursor: string | null = from; cursor !== null && pages.length < 40;) {
        const page = await readHistoryPage(db, { conversationId, direction: 'before', cursor });
        if (page.status !== 'ok') { pages.push(page); break; }
        pages.push([page.startPosition, page.endPosition, page.entries.map((entry) => entry.uuid).join(' ')]);
        cursor = page.reachedStart ? null : page.startCursor;
      }
      return pages;
    },
    timeline: (id: string) => readHistoryTimeline(db, id),
    locate: async (request: never) => {
      const found = await locateHistoryTurn(db, request);
      return found.status === 'found' ? { ...found, page: { ...found.page, entries: listed(found.page.entries) } } : found;
    },
    trail: (name: string, cursor: number | null, more = {}) => readTrail(adapterOf(name), facts(name, more), cursor),
    reply: (name: string, since: TranscriptAnchor | null, more = {}) => readFinalReply(adapterOf(name), facts(name, more), since),
    turn: (name: string, since: TranscriptAnchor | null, more = {}) => readTurnUserMessages(adapterOf(name), facts(name, more), since),
    owner: (name: string, marker: string, more = {}) => readOwnerReplies(adapterOf(name), facts(name, more), marker),
    latest: (name: string, more = {}) => readLatestTurnMessages(adapterOf(name), facts(name, more)),
  };
  const changes: Record<string, (...values: never[]) => void> = {
    sql: (text: string) => { db.exec(text); },
    write: (id: string, text: string) => { memory().set(`/s/${id}.jsonl`, Buffer.from(text)); },
    append: (id: string, text: string) => { memory().set(`/s/${id}.jsonl`, Buffer.concat([memory().get(`/s/${id}.jsonl`) ?? Buffer.alloc(0), Buffer.from(text)])); },
    turns: (id: string, ...values: [number, number, number?, number?]) => (changes.append as (id: string, text: string) => void)(id, turns(...values)),
    wide: (id: string, count: number) => (changes.append as (id: string, text: string) => void)(id, wide(count)),
    remove: (id: string) => { memory().delete(`/s/${id}.jsonl`); },
    archive: (id: string, archived: Archived) => { archives.set(id, archived); },
    window: (bytes: number) => setParseWindowBytesForTests(bytes),
    pageBytes: (bytes: number) => { pageBytes = bytes; },
    budget: (bytes: number) => setStitchMemoBudgetForTests(bytes),
    tick: (milliseconds: number) => { tick = milliseconds; },
    /** The file has only this much left when the next window of it is read. */
    shrink: (bytes: number) => { shrinkTo = bytes; },
  };

  const registered = (agentRegistry as unknown as { adapters: Map<string, AgentAdapter> }).adapters;
  for (const adapter of adapters) agentRegistry.register(adapter);
  Object.defineProperty(Object.prototype, 'open', { configurable: true, value: openInMemory });
  const answers: unknown[] = [];
  try {
    for (const [name, ...values] of steps) {
      const change = changes[name];
      if (change) {
        change(...values as never[]);
        continue;
      }
      asked = [];
      let answer: unknown;
      try {
        answer = shown(await questions[name](...values as never[]));
      } catch (error) {
        answer = { error: (error as Error).message };
      }
      answers.push([name, answer, ...asked]);
    }
  } finally {
    Reflect.deleteProperty(Object.prototype, 'open');
    for (const adapter of adapters) registered.delete(adapter.name);
    resetForTests();
    resetHistoryTimelinesForTests();
    resetIncrementalParseStateForTests();
    setParseWindowBytesForTests();
    archives.clear();
    for (const name of [...memory().keys()]) if (name.endsWith('.jsonl')) memory().delete(name);
    db.close();
  }
  return answers;
}

const literal = (value: unknown) => (value === null ? 'NULL' : typeof value === 'number' ? String(value) : `'${String(value).replaceAll("'", "''")}'`);
const insert = (table: string, row: Record<string, unknown>): Step => ['sql', `INSERT INTO ${table} (${Object.keys(row).join(', ')}) VALUES (${Object.values(row).map(literal).join(', ')})`];
const task = (id: string): Step => insert('tasks', { id, display_id: Number(id.slice(1)), title: `Task ${id}`, description: '', swimlane_id: 'lane', position: 0, created_at: 't', updated_at: 't' });
/** Session `s1` has the conversation `c1`, unless it says otherwise. The later the number, the newer it is. */
const session = (id: string, more: Record<string, unknown> = {}): Step => insert('sessions', {
  id, task_id: 't1', session_type: 'whole_agent', agent_session_id: id.replace('s', 'c'), command: 'agent', cwd: '/work', status: 'suspended', started_at: `2026-09-30T11:0${id.slice(1)}:00.000Z`, ...more,
});
const chunk = (seq: number, more: Record<string, unknown> = {}): Step => insert('memory_chunks', {
  doc_id: 'c1', seq, session_id: 's1', task_id: 't1', agent_session_id: 'c1', role: 'user', text: `piece ${seq}`, content_hash: `h${seq}`, token_estimate: 1, ts_start: 1000 + seq, turn_uuid_start: `turn-${seq}`, created_at: 't', ...more,
});
const jsonl = (...lines: object[]) => lines.map((line) => `${JSON.stringify(line)}\n`).join('');
const at = (second: number) => new Date(EPOCH + second * 1000).toISOString();
const user = (uuid: string, second: number, content: unknown, more: object = {}) => ({ type: 'user', uuid, timestamp: at(second), ...more, message: { role: 'user', content } });
const says = (uuid: string, second: number, ...content: unknown[]) => ({
  type: 'assistant', uuid, timestamp: at(second),
  message: { id: `m-${uuid}`, model: 'claude-test', usage: { input_tokens: 5, output_tokens: 7 }, content: content.map((part) => (typeof part === 'string' ? { type: 'text', text: part } : part)) },
});
const call = (id: string, name = 'Read', input: object = {}) => ({ type: 'tool_use', id, name, input });
const result = (id: string, content: string) => [{ type: 'tool_result', tool_use_id: id, content }];
const queued = (second: number, prompt: string, more: object = {}) => ({ type: 'attachment', timestamp: at(second), attachment: { type: 'queued_command', prompt, commandMode: 'prompt', origin: { kind: 'human' }, ...more } });
const bytesOf = (text: string) => Buffer.byteLength(text);

const entry = (uuid: string, ts: number, text = uuid): TranscriptEntry => ({ kind: 'user', uuid, ts, text });
const spoken = (uuid: string, ts: number, text = uuid): TranscriptEntry => ({ kind: 'assistant', uuid, ts, blocks: [{ type: 'text', text }] });
const archived = (revision: number, more: object = {}): Archived => ({
  revision, tail: 1,
  rows: [
    { start: 0, end: 100, entries: [entry('a1', 1), spoken('a2', 2)] },
    { start: 100, end: 200, entries: [entry('a3', 3), spoken('a4', 4, 'x'.repeat(20_010)), entry('a3', 3)] },
    { start: 200, end: 260, entries: [entry('a5', 5), spoken('a6', 6)] },
  ],
  ...more,
});
const WSL = JSON.stringify({ kind: 'wsl', distro: 'Ubuntu', homeLinux: '/home/dev', homeUnc: '\\\\wsl.localhost\\Ubuntu\\home\\dev', uncRoot: '\\\\wsl.localhost\\Ubuntu', env: {} });
const workflow = (id: string, more: Record<string, unknown> = {}): Step => insert('workflows', { id, title: `Flow ${id}`, state: 'draft', created_at: '2026-09-30T10:00:00.000Z', agent_name: 'plain', agent_session_id: `c-${id}`, agent_cwd: '/work', ...more });

const long = 'y'.repeat(20_000);
const oneSession: Step[][] = [
  // Found by any id, and read again only when the file changed.
  [task('t1'), session('s1'), ['session', 'nobody'], ['find', 'nobody'], ['find', 's1'], ['find', 'c1'], ['session', 's1'], ['turns', 'c1', 0, 2], ['session', 's1'], ['session', 'c1'], ['turns', 'c1', 2, 1], ['session', 's1'], ['remove', 'c1'], ['session', 's1']],
  // Each agent that lacks something, with nothing kept, then with only the index, then with the archive too.
  ...['whole', 'untimed', 'plain', 'mute', 'placed', 'broken', 'gone'].map((name): Step[] => [
    session('s1', { session_type: `${name}_agent` }), session('s2', { session_type: `${name}_agent`, agent_session_id: null }), ['session', 's1'], ['session', 's2'],
    chunk(0), chunk(1, { role: 'assistant', ts_start: null }), chunk(2, { role: 'tool_result', turn_uuid_start: null }), chunk(3, { role: 'system' }), chunk(4, { role: 'mixed', text: `${long}and more` }),
    chunk(5, { doc_id: 's2', agent_session_id: null }), ['session', 's1'], ['session', 's2'], ['saved', 'c1'], ['saved', 'nobody'],
    ['archive', 'c1', archived(1)], ['archive', 's2', archived(1, { tail: 3 })], ['session', 's1'], ['session', 's2'], ['saved', 'c1'],
    ['archive', 'c1', archived(1, { fails: true })], ['session', 's1'], ['turns', 'c1', 0, 1], ['session', 's1'],
  ]),
  // An archive that holds nothing, and a part of the index with no id of the conversation.
  [session('s1'), ['archive', 'c1', { revision: 1, tail: 1, rows: [{ start: 0, end: 0, entries: [] }] }], chunk(0, { agent_session_id: '' }), chunk(1), ['session', 's1'], ['saved', 'c1'], ['page', { conversationId: 'c1', direction: 'around' }]],
  // Where the row says the conversation is.
  [session('s1', { cli_target: WSL }), session('s2', { transcript_path: '/s/moved.jsonl' }), session('s3', { cli_target: 'no json', task_id: '' }), ['turns', 'c1', 0, 1], ['turns', 'moved', 5, 1], ['turns', 'c3', 0, 1], ['session', 's1'], ['session', 's2'], ['session', 's3']],
  // The agent of a workflow has no session.
  [workflow('w1', { agent_cli_target: WSL }), workflow('w2', { agent_name: 'nobody' }), workflow('w3', { agent_cwd: '' }), workflow('w4', { agent_name: null }), workflow('w5'), ['turns', 'c-w5', 0, 1], ['session', 'c-w5'], ['turns', 'c-w1', 0, 1], ['find', 'c-w1'], ['session', 'c-w1'], ['task', 'c-w1'], ['task', 'c-w1'], ['find', 'c-w2'], ['find', 'c-w3'], ['find', 'c-w4'], ['sql', 'DROP TABLE workflows'], ['find', 'c-w1']],
  // Long texts, each kind.
  [task('t1'), session('s1'), ['write', 'c1', jsonl(
    user('u1', 1, `${long}!`), user('u2', 2, long), says('a1', 3, `${long}${'z'.repeat(999)}`, { type: 'thinking', thinking: `${long}??` }, call('call-1', 'Write', { content: `${long}whole` })), user('r1', 4, result('call-1', `${long}result`)), { type: 'system', subtype: 'local_command', uuid: 'y1', timestamp: at(5), content: `<command-name>/${long}</command-name>` },
  )], ['session', 's1']],
  // More than one read holds.
  [task('t1'), session('s1'), ['window', 1500], ['turns', 'c1', 0, 12], ['session', 's1'], ['turns', 'c1', 12, 2], ['session', 's1']],
];

const joined: Step[][] = [
  // A session, a second one in between, and the first again.
  [task('t1'), session('s1'), session('s2', { session_type: 'plain_agent', isolated_swimlane_id: 'lane-2', exited_at: 'then' }), ['turns', 'c1', 0, 2], ['turns', 'c2', 2, 1], ['task', 's1'], ['append', 'c1', jsonl(says('late', 600, 'after all', call('call-9')))], ['task', 's2'], ['task', 'c2'], ['revision', 't1', 1], ['revision', 't1', 2], ['revision', 't1', 3], ['revision', 't2', 1], ['sql', "UPDATE tasks SET title = 'Renamed'"], ['task', 's1'], ['sql', 'DELETE FROM tasks'], ['task', 's1']],
  // A resumed session repeats what came before. One that only repeats adds no divider.
  [task('t1'), session('s1'), session('s2'), ['turns', 'c1', 0, 2], ['turns', 'c2', 0, 2], ['task', 's1'], ['turns', 'c2', 2, 1], ['task', 's1'], ['turns', 'c1', 3, 1], ['task', 's1']],
  // Several results under one id, and a crossing at one of them.
  [task('t1'), session('s1'), session('s2'), ['write', 'c1', jsonl(says('a', 1, 'both', call('x'), call('y')), user('r', 5, [...result('x', 'one'), ...result('y', 'two')]))], ['write', 'c2', jsonl(says('a', 1, 'both', call('x'), call('y')), user('b', 2, 'between'), user('r', 5, [...result('x', 'one'), ...result('y', 'two')]), user('c', 5, 'at the same time'))], ['task', 's1']],
  // No row for the id, and the task the app has it under.
  [task('t1'), session('s1'), session('s2'), ['turns', 'c1', 0, 1], ['turns', 'c2', 1, 1], ['task', 'placeholder'], ['task', 'placeholder', 't1'], ['task', 'placeholder', 't2'], ['task', 'placeholder', ''], ['task', 's1', 't2']],
  // A session of no task.
  [session('s1', { task_id: '' }), session('s2', { task_id: '' }), ['turns', 'c1', 0, 1], ['turns', 'c2', 1, 1], ['task', 's1'], ['task', 's1']],
  // One file is gone: the archive, the index, and which agent it was.
  [task('t1'), session('s1', { session_type: 'plain_agent' }), session('s2'), ['turns', 'c1', 0, 1], ['turns', 'c2', 1, 1], ['task', 's1'], ['remove', 'c1'], ['task', 's1'], ['archive', 'c1', archived(1)], ['task', 's1'], ['task', 's1'], ['archive', 'c1', archived(2)], ['task', 's1'], ['remove', 'c2'], ['task', 's1'], ['revision', 't1', 1], ['revision', 't1', 5]],
  [task('t1'), session('s1', { session_type: 'mute_agent' }), session('s2'), chunk(0), chunk(1, { role: 'assistant' }), ['turns', 'c2', 0, 1], ['task', 's1'], ['task', 's1'], chunk(2), ['task', 's1']],
  // More sessions of the task, a session with no id yet, and one conversation under two sessions.
  [task('t1'), session('s1'), ['turns', 'c1', 0, 1], ['task', 's1'], session('s2', { agent_session_id: null }), ['task', 's1'], ['task', 's1'], session('s3', { agent_session_id: 'c1' }), ['task', 's1'], ['sql', "DELETE FROM sessions WHERE id = 's2'"], ['task', 's1'], ['task', 's1']],
  // More revisions than are kept.
  [task('t1'), session('s1'), ...Array.from({ length: 6 }, (_, turn): Step[] => [['turns', 'c1', turn, 1], ['task', 's1']]).flat(), ...[1, 2, 3, 4, 5, 6].map((revision): Step => ['revision', 't1', revision])],
  // More tasks than are kept.
  [...Array.from({ length: 66 }, (_, index): Step[] => [task(`t${index}`), session(`s${index}`, { task_id: `t${index}`, started_at: '2026-09-30T11:00:00.000Z' }), ['turns', `c${index}`, index, 1], ['task', `s${index}`]]).flat(), ['held'], ['revision', 't0', 1], ['revision', 't1', 1], ['revision', 't2', 1], ['revision', 't65', 1], ['task', 's0'], ['task', 's65']],
  // The lists of the tasks have a limit in bytes.
  [task('t1'), task('t2'), task('t3'), session('s1'), session('s2', { task_id: 't2' }), session('s3', { task_id: 't3' }), ['turns', 'c1', 0, 4], ['turns', 'c2', 0, 4], ['turns', 'c3', 0, 4], ['budget', 3200], ['held'], ['task', 's1'], ['held'], ['task', 's2'], ['held'], ['task', 's1'], ['task', 's3'], ['held'], ['revision', 't1', 1], ['revision', 't2', 1], ['task', 's2'], ['task', 's1']],
  // A window that moves on, and the extent of each conversation.
  [task('t1'), session('s1'), session('s2', { session_type: 'untimed_agent' }), ['window', 1500], ['turns', 'c1', 0, 12], ['turns', 'c2', 12, 12], ['task', 's1'], ['turns', 'c2', 24, 1], ['task', 's1']],
];

const inFile = [task('t1'), session('s1'), ['window', 1500] as Step];
const end = (text: string) => `j:${bytesOf(text)}`;
const forty = turns(0, 40);
const paged: Step[][] = [
  // A long file: every page, each way, and what a request can say wrong.
  [...inFile, ['turns', 'c1', 0, 40], ['walk', 'c1', end(forty)], ['page', { conversationId: 's1', direction: 'after', cursor: 'j:0' }], ['page', { conversationId: 'c1', direction: 'after', cursor: 'j:0', untilPosition: 500 }], ['page', { conversationId: 'c1', direction: 'around', position: 6000 }], ['page', { conversationId: 'c1', direction: 'around' }], ['page', { conversationId: 'c1', direction: 'after', cursor: 'j:0', maxBytes: 400 }],
    ['page', { conversationId: 'nobody', direction: 'around' }], ['page', { conversationId: 'c1', direction: 'before', cursor: 'nonsense' }], ['page', { conversationId: 'c1', direction: 'before' }], ['page', { conversationId: 'c1', direction: 'around', sourceToken: 'jsonl:another' }], ['page', { conversationId: 'c1', direction: 'around', sourceToken: 'archive:4' }], ['archive', 'c1', archived(1)], ['page', { conversationId: 'c1', direction: 'before', cursor: 'nonsense' }]],
  // A page repeats an entry, and one text is long.
  [task('t1'), session('s1'), ['pageBytes', 1_000_000], ['write', 'c1', jsonl(user('u1', 1, 'first'), user('u1', 1, 'first'), says('a1', 2, `${long}end`))], ['page', { conversationId: 'c1', direction: 'around', position: 0 }]],
  // Each agent without a file, before and after the archive has it.
  ...['whole', 'mute', 'broken', 'gone'].map((name): Step[] => [
    session('s1', { session_type: `${name}_agent` }), session('s2', { session_type: `${name}_agent`, agent_session_id: null }), ['page', { conversationId: 'c1', direction: 'around' }], ['page', { conversationId: 's2', direction: 'around' }], ['archive', 'c1', archived(3)], ['archive', 's2', archived(3)],
    ['page', { conversationId: 'c1', direction: 'around', position: 150 }], ['page', { conversationId: 's2', direction: 'around' }], ['walk', 'c1', 'j:260'], ['page', { conversationId: 'c1', direction: 'after', cursor: 'j:100', untilPosition: 190 }], ['page', { conversationId: 'c1', direction: 'after', cursor: 'j:260' }], ['page', { conversationId: 'c1', direction: 'after', cursor: 'nonsense' }], ['page', { conversationId: 'c1', direction: 'after' }],
    ['page', { conversationId: 'c1', direction: 'after', cursor: 'j:200', sourceToken: 'archive:3' }], ['page', { conversationId: 'c1', direction: 'after', cursor: 'j:200', sourceToken: 'archive:2' }], ['page', { conversationId: 'c1', direction: 'after', cursor: 'j:200', sourceToken: 'jsonl:of-the-file' }],
    ['archive', 'c1', archived(3, { fails: true })], ['page', { conversationId: 'c1', direction: 'around', position: 150 }],
  ]),
  // A timeline, taken again until the file is a quarter larger, another file, or shorter.
  [...inFile, ['turns', 'c1', 0, 40], ['timeline', 'c1'], ['timeline', 's1'], ['turns', 'c1', 40, 5], ['timeline', 'c1'], ['turns', 'c1', 45, 10], ['timeline', 'c1'], ['write', 'c1', ''], ['timeline', 'c1'], ['turns', 'c1', 100, 60], ['timeline', 'c1'], ['write', 'c1', ''], ['turns', 'c1', 0, 30], ['timeline', 'c1'], ['remove', 'c1'], ['timeline', 'c1']],
  // More timelines than are kept: the first is made anew, and the last is not.
  [['window', 1500], ...Array.from({ length: 34 }, (_, index): Step[] => [session(`s${index}`, { task_id: '', started_at: '2026-09-30T11:00:00.000Z' }), ['turns', `c${index}`, 0, 30], ['timeline', `c${index}`]]).flat(), ...['c0', 'c33'].flatMap((id): Step[] => [['turns', id, 30, 1], ['timeline', id]])],
  // Times that go back, no times, and a clock that runs out.
  [...inFile, ['turns', 'c1', 0, 30, -1], ['timeline', 'c1']], [...inFile, ['turns', 'c1', 0, 30, 0], ['timeline', 'c1'], ['timeline', 'c1']], [...inFile, ['turns', 'c1', 0, 40], ['tick', 1000], ['timeline', 'c1'], ['tick', 0], ['timeline', 'c1']], [...inFile, ['turns', 'c1', 0, 1], ['timeline', 'c1']],
  ...['untimed', 'plain', 'mute', 'broken', 'gone', 'placed'].map((name): Step[] => [session('s1', { session_type: `${name}_agent` }), ['turns', 'c1', 0, 2], ['timeline', 'c1'], ['timeline', 'nobody']]),
  // Where the agent said its file is.
  [session('s1', { transcript_path: '/s/moved.jsonl', cli_target: WSL }), ['window', 1500], ['turns', 'moved', 0, 30], ['page', { conversationId: 'c1', direction: 'around', position: 3000 }], ['timeline', 'c1'], ['timeline', 'c1'], ['locate', { sessionId: 's1', turnUuid: 'user-3' }]],
  [session('s1', { agent_session_id: null }), ['timeline', 's1'], ['archive', 'c2', archived(1)], session('s2'), ['timeline', 's2']],
];

const located: Step[][] = [
  // By its time, by the index, by neither, and never.
  [...inFile, ['turns', 'c1', 0, 60], ['locate', { sessionId: 's1', turnUuid: 'user-59' }], ['locate', { sessionId: 's1', turnUuid: 'user-20', turnTs: EPOCH + 20 * 60_000 }], ['locate', { sessionId: 'c1', turnUuid: 'user-0', turnTs: 5 }], ['locate', { sessionId: 's1', turnUuid: 'user-50', turnTs: EPOCH * 2 }], ['locate', { sessionId: 's1', turnUuid: 'assistant-30' }], ['locate', { sessionId: 's1', turnUuid: 'user-10', turnTs: EPOCH + 14 * 60_000 }], ['locate', { sessionId: 's1', turnUuid: 'user-18', turnTs: EPOCH + 14 * 60_000 }],
    ['locate', { sessionId: 's1', turnUuid: 'nobody', turnTs: EPOCH }], ['locate', { sessionId: 'nobody', turnUuid: 'user-1' }], chunk(0, { turn_uuid_start: 'user-7', ts_start: EPOCH + 7 * 60_000 }), chunk(1, { turn_uuid_start: 'user-8', agent_session_id: null }), chunk(2, { turn_uuid_start: 'user-9', ts_start: null }), chunk(3, { turn_uuid_start: 'user-11', agent_session_id: '', ts_start: EPOCH + 11 * 60_000 }),
    ['locate', { sessionId: 's1', turnUuid: 'user-11' }], ['locate', { sessionId: 's1', turnUuid: 'user-11', chunkId: 4 }],
    ['locate', { sessionId: 's1', turnUuid: 'user-7' }], ['locate', { sessionId: 's1', turnUuid: 'user-9' }], ['locate', { sessionId: 's1', turnUuid: 'user-7', chunkId: 1 }], ['locate', { sessionId: 's1', turnUuid: 'user-7', chunkId: 2 }], ['locate', { sessionId: 's1', turnUuid: 'user-7', chunkId: 99, turnTs: null }], ['sql', 'DROP TABLE memory_chunks'], ['locate', { sessionId: 's1', turnUuid: 'user-7' }], ['locate', { sessionId: 's1', turnUuid: 'user-7', chunkId: 1 }]],
  // Among the conversations of a task: the three newest.
  [task('t1'), ['window', 1500], ...[1, 2, 3, 4].flatMap((number): Step[] => [session(`s${number}`), ['turns', `c${number}`, number * 100, 20]]), session('s5', { agent_session_id: 'c4' }), session('s6', { agent_session_id: null }), ['locate', { sessionId: 's1', turnUuid: 'user-301' }], ['locate', { sessionId: 's1', turnUuid: 'user-201' }], ['locate', { sessionId: 's1', turnUuid: 'user-101' }], ['locate', { sessionId: 's6', turnUuid: 'user-419' }]],
  // A session of no task.
  [session('s1', { task_id: '' }), session('s2', { task_id: '' }), ['window', 1500], ['turns', 'c1', 0, 20], ['turns', 'c2', 20, 20], ['locate', { sessionId: 's1', turnUuid: 'user-3' }], ['locate', { sessionId: 's1', turnUuid: 'user-23' }]],
  // Times that say nothing or the wrong place, no times, and an archive.
  [...inFile, ['turns', 'c1', 0, 30, -1], ['locate', { sessionId: 's1', turnUuid: 'user-3', turnTs: EPOCH - 3 * 60_000 }]], [...inFile, ['turns', 'c1', 0, 30, 0], ['locate', { sessionId: 's1', turnUuid: 'user-3', turnTs: EPOCH }]],
  [task('t1'), session('s1', { session_type: 'untimed_agent' }), ['window', 1500], ['turns', 'c1', 0, 30], ['locate', { sessionId: 's1', turnUuid: 'user-3', turnTs: EPOCH }]], [task('t1'), session('s1', { session_type: 'plain_agent' }), ['window', 1500], ['turns', 'c1', 0, 30], ['locate', { sessionId: 's1', turnUuid: 'user-3' }]],
  [task('t1'), session('s1'), ['archive', 'c1', archived(1)], ['locate', { sessionId: 's1', turnUuid: 'a1' }], ['locate', { sessionId: 's1', turnUuid: 'a6' }], ['locate', { sessionId: 's1', turnUuid: 'a9', turnTs: 3 }]],
  // An agent whose reads fail, without an archive and with one.
  [task('t1'), session('s1', { session_type: 'broken_agent' }), ['turns', 'c1', 0, 3], ['locate', { sessionId: 's1', turnUuid: 'user-1' }], ['locate', { sessionId: 's1', turnUuid: 'user-1', turnTs: EPOCH }], ['archive', 'c1', archived(1)], ['locate', { sessionId: 's1', turnUuid: 'a3', turnTs: 3 }]],
  // Out of time at each place it looks at the clock.
  ...[7000, 3000, 1000, 90, 95].map((milliseconds): Step[] => [...inFile, ['turns', 'c1', 0, 60], ['tick', milliseconds], ['locate', { sessionId: 's1', turnUuid: 'user-2', turnTs: EPOCH + 40 * 60_000 }]]),
];

const MARKER = 'approval-0123456789ab';
const asked = (answer: string) => user('answer', 6, result('box', 'Your questions have been answered.'), { toolUseResult: { questions: [{ question: 'Proceed?', header: 'Reset', options: [{ label: 'Yes', description: 'Resets it.' }, { label: 'No', description: 'Nothing.' }], multiSelect: false }], answers: { 'Proceed?': answer }, annotations: {} } });
const opening = jsonl(user('u1', 1, 'the opening'), says('a1', 2, 'Working on it.', call('mcp-1', 'mcp__app__ask')));
const conversationText = opening + jsonl(
  user('r1', 3, result('mcp-1', `Ask first. (${MARKER})`)), says('a2', 4, 'May I? See [the plan](https://www.figma.com/design/abc/Plan) and https://docs.google.com/document/d/1/edit', call('box', 'AskUserQuestion')), asked('Yes'), queued(7, 'and hurry'), queued(7, 'a notice', { commandMode: 'task-notification' }), says('a3', 8, 'Drawn: https://www.figma.com/design/xyz and https://www.figma.com/design/abc'), user('u2', 9, 'go on'), says('a4', 10, `Named: [Shape](https://www.figma.com/design/xyz)\n\n${'word '.repeat(120)}`),
);
const since = (byteOffset: number, more: object = {}) => ({ agentSessionId: 'c1', byteOffset, ...more });
const everyRead = (name: string, more: object = {}): Step[] => [['trail', name, null, more], ['reply', name, null, more], ['turn', name, since(0), more], ['owner', name, MARKER, more], ['latest', name, more]];
const small = turns(0, 5);
const read: Step[][] = [
  ...['whole', 'untimed', 'plain', 'mute'].flatMap((name): Step[][] => [everyRead(name), [['write', 'c1', conversationText], ...everyRead(name)], [['write', 'moved', conversationText], ...everyRead(name, { transcriptPath: '/s/moved.jsonl', cliTarget: JSON.parse(WSL) })]]),
  // The file is gone between the question where it is and the one for its size.
  everyRead('late'),
  // What the user typed in between cannot be read: a yes could have been taken back.
  ...['unqueued', 'silent'].map((name): Step[] => [['write', 'c1', conversationText], ...everyRead(name)]),
  // A file that gets shorter between the question for its size and the read.
  everyRead('whole').flatMap((step): Step[] => [['write', 'c1', conversationText], ['wide', 'c1', 24], ['shrink', bytesOf(opening)], step]),
  [['write', 'c1', conversationText], ['shrink', bytesOf(opening)], ['turn', 'whole', since(bytesOf(opening) + 1)], ['write', 'c1', conversationText], ['shrink', bytesOf(opening)], ['reply', 'whole', since(bytesOf(opening) + 1)]],
  // A file with nothing in it.
  [['write', 'c1', ''], ...everyRead('whole'), ['reply', 'whole', since(0)]],
  // What is added since the last read, a line that is only half there, and a file that got shorter.
  [['write', 'c1', small], ['trail', 'whole', null], ['trail', 'whole', bytesOf(small) - 1], ['turns', 'c1', 5, 1], ['trail', 'whole', bytesOf(small) - 1], ['append', 'c1', '{"type":"assis'], ['trail', 'whole', bytesOf(small) - 1], ['trail', 'whole', 1_000_000], ['trail', 'plain', 12], ['turn', 'whole', since(1_000_000)], ['reply', 'whole', since(1_000_000)]],
  // The reply of a turn: from its start, of another conversation, at the end, past it, and of no agent's words.
  [['write', 'c1', conversationText], ...[0, bytesOf(opening), bytesOf(opening) - 1, bytesOf(conversationText), bytesOf(conversationText) + 1].flatMap((byte): Step[] => [['reply', 'whole', since(byte)], ['turn', 'whole', since(byte)]]), ['reply', 'whole', since(0, { agentSessionId: 'c2' })], ['turn', 'whole', since(0, { agentSessionId: 'c2' })], ['turn', 'whole', null], ['turn', 'whole', since(0, { opensConversation: true })], ['turn', 'whole', since(5, { opensConversation: true })], ['reply', 'plain', since(0)], ['owner', 'whole', 'another marker']],
  // Longer than each read goes.
  ...[1, 5, 7, 24].map((count): Step[] => [['write', 'c1', conversationText], ['wide', 'c1', count], ...everyRead('whole'), ['reply', 'whole', since(0)], ['append', 'c1', jsonl(says('last', 90, 'the very end'))], ['reply', 'whole', since(0)], ['trail', 'whole', 0]]),
  // Longer than a turn may be.
  [['write', 'c1', conversationText], ['wide', 'c1', 128], ['turn', 'whole', since(0)], ['wide', 'c1', 1], ['turn', 'whole', since(0)]],
  // A first turn of more than 8 MB, whose reply is read from the end and whose messages of the user from the start.
  [['write', 'c1', conversationText], ['wide', 'c1', 48], ['turn', 'whole', since(0, { opensConversation: true })], ['turn', 'whole', since(0)]],
  // One line that is longer than a window.
  [['write', 'c1', conversationText + jsonl(user('huge', 30, 'h'.repeat(600_000)), says('last', 31, 'after it'))], ...everyRead('whole')],
];

const inMemory = { files: { '/s/kept.txt': '' }, now: NOW };
export const recordings = {
  'transcript-sessions': { call: run, inputs: oneSession.map((steps) => [steps]), ...inMemory },
  'transcript-tasks': { call: run, inputs: joined.map((steps) => [steps]), ...inMemory },
  'transcript-pages': { call: run, inputs: paged.map((steps) => [steps]), ...inMemory },
  'transcript-locate': { call: run, inputs: located.map((steps) => [steps]), ...inMemory },
  'transcript-reads': { call: run, inputs: read.map((steps) => [steps]), ...inMemory },
  'transcript-clamp': { call: clampSpan, inputs: [[''], [long], [`${long}a`], [`${'y'.repeat(19_998)}\u{1F600}b`], ['\u00e9'.repeat(20_000)], ['\u6f22'.repeat(20_003)]] },
};
