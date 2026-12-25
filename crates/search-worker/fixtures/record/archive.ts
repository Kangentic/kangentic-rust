// The archive of the conversations, over files whose times a step sets and an agent whose lines are entries already.
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import { brotliCompressSync } from 'node:zlib';
import Database from 'better-sqlite3';
import { runProjectMigrations } from '../../../../src/main/db/migrations/project-schema';
import {
  TranscriptArchive, archiveRowLineStart, readArchivedConversation, readArchivedPage, resetArchiveReadCacheForTests,
} from '../../../../src/main/retrieval/archive/transcript-archive';

type Json = unknown;
type Step = [string, ...Json[]];

const NOW = '2026-12-24T09:08:07.654Z';
const ALL = Number.MAX_SAFE_INTEGER;

const several = <Item>(count: number, make: (index: number) => Item) => Array.from({ length: count }, (_, index) => make(index));
const literal = (value: Json) => (value === null || value === undefined ? 'NULL' : typeof value === 'number' ? String(value) : `'${String(value).replaceAll("'", "''")}'`);
const insert = (table: string, row: Record<string, Json>) => `INSERT INTO ${table} (${Object.keys(row).join(', ')}) VALUES (${Object.values(row).map(literal).join(', ')})`;
const session = (id: string, conversation: string | null, more: Record<string, Json> = {}): Step => ['sql', insert('sessions', { id, task_id: 't', session_type: 'claude_agent', agent_session_id: conversation, command: 'c', cwd: `/w/${id}`, started_at: '2026-12-01T00:00:00.000Z', ...more })];

// The agent.
const line = (entry: Json) => JSON.stringify(entry);
const user = (index: number, text = `Question ${index}: café?`) => line({ kind: 'user', uuid: `u${index}`, ts: index, text });
const assistant = (index: number, message = `m${index}`) => line({ message, kind: 'assistant', uuid: `a${index}`, ts: index, model: 'opus', usage: { inputTokens: index, outputTokens: 1, cacheCreationInputTokens: 0, cacheReadInputTokens: 0 }, blocks: [{ type: 'text', text: `Answer ${index} 😀` }] });
const note = (subtype: string) => line({ kind: 'system', uuid: subtype, ts: 1, subtype, text: subtype });
const turns = (count: number, from = 0) => several(count, (index) => `${user(from + index)}\n${assistant(from + index, `m${Math.floor((from + index) / 2)}`)}\n`).join('');

/** From one line end to another. The last window ends with the file, whether its last line does or not. */
function windowOf(bytes: Buffer, conversationId: string, start: number, maximum: number, seen: Set<string>) {
  const total = bytes.length;
  const stop = Math.min(total, start + maximum);
  let end = stop === 0 ? -1 : bytes.lastIndexOf(10, stop - 1);
  if (end <= start && stop < total) end = bytes.indexOf(10, stop);
  const entries: Json[] = [];
  let position = archiveRowLineStart(start);
  while (end >= 0 && position < end) {
    const next = bytes.indexOf(10, position);
    const text = bytes.subarray(position, next).toString('utf8');
    if (text === 'THROW') throw new Error('bad window');
    if (text !== '') {
      const { message, ...entry } = JSON.parse(text) as { message?: string; usage?: Json };
      if (message !== undefined) {
        if (seen.has(message)) delete entry.usage;
        seen.add(message);
      }
      entries.push({ ...entry, origin: { conversationId, position } });
    }
    position = next + 1;
  }
  return { entries, nextByteOffset: stop === total || end < 0 ? total : end, totalBytes: total };
}

async function archiving(steps: Step[], windowBytes: number): Promise<Json[]> {
  resetArchiveReadCacheForTests();
  const database = new Database(':memory:');
  runProjectMigrations(database);
  database.exec('PRAGMA foreign_keys = OFF');
  const files = new Map<string, { bytes: Buffer; mtimeMs: number }>();
  const file = (path: string) => { const found = files.get(path); if (!found) throw new Error('ENOENT'); return found; };
  Object.assign(fs.promises, {
    stat: async (path: string) => ({ size: file(path).bytes.length, mtimeMs: file(path).mtimeMs }),
    open: async (path: string) => {
      const { bytes } = file(path);
      return { read: async (buffer: Buffer, offset: number, length: number, position: number) => { bytes.copy(buffer, offset, position, position + length); }, close: async () => undefined };
    },
  });
  let calls: Json[] = [];
  const locateSessionHistoryFile = async (id: string, cwd: string, place: { kind: string } | null, reported: string | null) => {
    calls.push(['locate', id, cwd, place?.kind ?? null, reported]);
    if (id === 'broken') throw new Error('no home');
    if (id === 'blank') return '';
    if (reported) return reported;
    return files.has(`/t/${id}.jsonl`) || id === 'vanished' ? `/t/${id}.jsonl` : null;
  };
  const parseTranscriptWindow = async (id: string, _cwd: string, start: number, maximum: number, seen: Set<string>, _place: Json, reported: string | null) => {
    calls.push(['window', id, start, maximum, [...seen]]);
    return windowOf(file(reported ?? `/t/${id}.jsonl`).bytes, id, start, maximum, seen);
  };
  const adapters: Record<string, Json> = { claude_agent: { locateSessionHistoryFile, parseTranscriptWindow }, aider: { locateSessionHistoryFile } };
  const archive = new TranscriptArchive({
    getDb: (project) => { if (project !== 'p') throw new Error('no such project'); return database; },
    getAdapter: (type) => adapters[type] as never,
    windowBytes,
    mayReadPlace: async (place) => { calls.push(['place', place?.kind ?? null]); return place?.kind !== 'wsl' || place.distro !== 'Stopped'; },
  });
  let kept: Json;
  const run: Record<string, (...values: never[]) => Json> = {
    file: (path: string, text: string | null, mtimeMs: number) => { if (text === null) files.delete(path); else files.set(path, { bytes: Buffer.from(text), mtimeMs }); return null; },
    append: (path: string, text: string, mtimeMs: number) => { files.set(path, { bytes: Buffer.concat([file(path).bytes, Buffer.from(text)]), mtimeMs }); return null; },
    sql: (text: string) => { database.exec(text); return null; },
    archive: (id: string, project = 'p') => archive.archiveSession(project, id),
    sweep: async (allowed: number, project = 'p') => { let asked = 0; const result = await archive.sweep(project, () => { asked += 1; return asked <= allowed; }); return [result, asked]; },
    state: () => database.prepare('SELECT * FROM transcript_archive_state ORDER BY agent_session_id').all(),
    rows: () => database.prepare('SELECT agent_session_id, row_start, piece, piece_count, source_end, entry_count FROM transcript_archive_rows ORDER BY agent_session_id, row_start, piece').all(),
    count: () => database.prepare('SELECT COUNT(*) AS found FROM transcript_archive_rows').all(),
    read: async (id: string, maximum: number) => {
      const read = await readArchivedConversation(database, id, maximum);
      const isKept = read !== null && read === kept;
      kept = read;
      return read && [read.entries, archiveRowLineStart(read.omittedBytes), read.totalBytes, isKept];
    },
    page: (id: string, direction: 'before' | 'after' | 'around', position: number) => readArchivedPage(database, id, direction, position),
    close: () => { database.close(); return null; },
  };
  const answers: Json[] = [];
  for (const [name, ...values] of steps) {
    calls = [];
    const answer = await run[name](...(values as never[]));
    answers.push([answer, calls]);
  }
  return answers;
}

const C = '/t/c1.jsonl';
const reads = (id: string): Step[] => [['read', id, ALL], ['read', id, ALL], ['read', id, 300], ['read', id, 0]];
const pages = (id: string, positions: number[]): Step[] => positions.flatMap((position) => (['before', 'after', 'around'] as const).map((direction): Step => ['page', id, direction, position]));

// Text no compression makes much smaller.
const noise = (length: number) => { let text = ''; for (let index = 0; text.length < length; index += 1) text += createHash('sha256').update(String(index)).digest('base64'); return text.slice(0, length); };

// Rows as the Electron app wrote them.
const stored = (id: string, rowStart: number, sourceEnd: number, content: string | Buffer, more: Record<string, number> = {}) => {
  const { piece = 0, pieces = 1 } = more;
  const payload = typeof content === 'string' ? brotliCompressSync(Buffer.from(content)) : content;
  return `INSERT INTO transcript_archive_rows VALUES ('${id}', ${rowStart}, ${piece}, ${pieces}, ${sourceEnd}, 1, x'${payload.toString('hex')}')`;
};
const known = (id: string, revision = 1) => insert('transcript_archive_state', { agent_session_id: id, revision, updated_at: NOW });
const at = (position: number, text: string) => ({ kind: 'user', uuid: text, ts: position, text, origin: { conversationId: 'e', position } });
const halves = brotliCompressSync(Buffer.from(JSON.stringify([at(0, 'whole')])));

const cases: [Step[], number][] = [
  // One conversation, from its first window to one that goes on, is torn, and is rewritten.
  [[
    session('s1', 'c1'), ['file', C, turns(4), 1000.5], ['archive', 's1'], ['state'], ['rows'], ...reads('c1'), ['archive', 's1'], ['state'], ...pages('c1', [0, 1, 300, 1000, 100000]),
    ['append', C, turns(3, 4), 2000], ['archive', 'c1'], ['state'], ['rows'], ...reads('c1'),
    ['append', C, '{"kind":"user","uuid":"torn', 3000], ['archive', 's1'], ['read', 'c1', ALL], ['append', C, '","ts":9,"text":"whole"}\n', 4000], ['archive', 's1'], ['read', 'c1', ALL],
    ['file', C, turns(5, 10), 5000], ['archive', 's1'], ['state'], ['rows'], ['read', 'c1', ALL],
    ['file', C, turns(1, 20), 6000], ['archive', 's1'], ['state'], ['rows'], ['read', 'c1', ALL],
    ['file', C, null, 0], ['archive', 's1'], ['read', 'c1', ALL],
  ], 300],
  [[session('s1', 'c1'), ['file', C, turns(6), 1], ['archive', 's1'], ['rows'], ['state'], ['read', 'c1', ALL]], 1000000],
  [[session('s1', 'c1'), ['file', C, turns(40), 1], ['archive', 's1'], ['count'], ['file', C, turns(41, 100), 2], ['archive', 's1'], ['count'], ['sql', 'DELETE FROM sessions'], ['sweep', 1], ['count'], ['sweep', 2], ['count'], ['sweep', 3], ['count'], ['state'], ['sweep', 99], ['count'], ['state'], ['read', 'c1', ALL]], 10],
  // Nothing to archive.
  [[
    session('s1', 'c1'), ['file', C, '', 1], ['archive', 's1'], ['state'], ['read', 'c1', ALL], ['file', C, `${note('truncated')}\n`, 2], ['archive', 's1'], ['state'], ['rows'],
    ['file', C, `${note('truncated')}\n${note('compaction')}\n`, 3], ['archive', 's1'], ['state'], ['read', 'c1', ALL], ['page', 'c1', 'around', 5],
    ['file', C, '', 4], ['archive', 's1'], ['state'], ['read', 'c1', ALL],
  ], 300],
  // An adapter that fails, before and after a row was replaced.
  [[
    session('s1', 'c1'), ['file', C, 'THROW\n', 1], ['archive', 's1'], ['state'], ['file', C, turns(2), 2], ['archive', 's1'], ['read', 'c1', ALL], ['file', C, `${turns(2, 5)}THROW\n${turns(2)}`, 3],
    ['archive', 's1'], ['state'], ['rows'], ['read', 'c1', ALL], ['sweep', 99], ['state'], ['file', C, turns(3, 5), 4], ['sweep', 99], ['state'], ['read', 'c1', ALL],
  ], 300],
  // What the state says is not to be trusted.
  ...['resume_offset = 999999', "check_hash = 'other'", 'check_hash = NULL', "carry = '[1,\"m1\",null]'", "carry = '{}'", "carry = 'no json'", 'carry = NULL', "source_path = '/elsewhere'", 'source_path = NULL', 'source_size = NULL, resume_offset = 0', 'source_mtime_ms = 7'].map((change): [Step[], number] => [[
    session('s1', 'c1'), ['file', C, turns(4), 1], ['archive', 's1'], ['sql', `UPDATE transcript_archive_state SET ${change}`], ['archive', 's1'], ['append', C, turns(1, 4), 2], ['archive', 's1'], ['state'], ['read', 'c1', ALL],
  ], 300]),
  // Sessions of all kinds.
  [[
    session('none', null), session('empty', ''), session('other', 'c2', { session_type: 'unknown' }), session('aider', 'c3', { session_type: 'aider' }), session('broken', 'broken'), session('blank', 'blank'), session('vanished', 'vanished'), session('missing', 'missing'),
    session('stopped', 'c4', { cli_target: '{"kind":"wsl","distro":"Stopped"}' }), session('running', 'c5', { cli_target: '{"kind":"wsl","distro":"Ubuntu","home":"/home/dev"}' }), session('odd', 'c6', { cli_target: 'no json' }),
    ['file', '/t/c4.jsonl', turns(1), 4], ['file', '/t/c5.jsonl', turns(1), 5], ['file', '/t/c6.jsonl', turns(1), 3],
    ...['nobody', 'none', 'empty', 'other', 'aider', 'broken', 'blank', 'vanished', 'missing', 'stopped', 'running', 'odd'].map((id): Step => ['archive', id]), ['archive', 'running', 'gone'], ['sweep', 99, 'gone'], ['state'],
    ['append', '/t/c5.jsonl', turns(1, 1), 9], ['append', '/t/c6.jsonl', turns(1, 1), 8], ['sweep', 99], ['state'],
  ], 5000],
  // The path a session was told, or an older one of the same conversation.
  [[
    session('new', 'c1', { started_at: '2026-12-03T00:00:00.000Z' }), session('older', 'c1', { started_at: '2026-12-02T00:00:00.000Z', transcript_path: '/told/older.jsonl' }), session('oldest', 'c1', { transcript_path: '/told/oldest.jsonl' }),
    ['file', '/told/older.jsonl', turns(1), 1], ['file', '/told/oldest.jsonl', turns(2), 2], ['archive', 'new'], ['archive', 'oldest'], ['archive', 'c1'], ['state'], ['sweep', 99], ['state'],
  ], 5000],
  // A sweep that is told to stop, at every place it asks.
  ...several(9, (allowed): [Step[], number] => [[
    session('s1', 'c1'), session('s2', 'c2'), session('s3', 'c3', { session_type: 'aider' }), ['file', C, turns(1), 20], ['file', '/t/c2.jsonl', turns(1), 10], ['sql', [known('orphan'), stored('gone', 0, 5, '[]')].join(';\n')],
    ['sweep', allowed], ['state'], ['rows'],
  ], 5000]),
  // A row of several pieces, one of which goes missing.
  [[session('s1', 'c1'), ['file', C, `${user(1)}\n${user(2, noise(110000))}\n${user(3)}\n`, 1], ['archive', 's1'], ['rows'], ['read', 'c1', ALL], ['sql', 'DELETE FROM transcript_archive_rows WHERE piece = 1; UPDATE transcript_archive_state SET revision = 9'], ['read', 'c1', ALL], ['page', 'c1', 'around', 200]], 400],
  // What the Electron app wrote, and what nothing wrote.
  [[
    ['sql', [
      known('e'), stored('e', 0, 9, JSON.stringify([at(0, 'a'), at(5, 'b')])), stored('e', 9, 19, JSON.stringify([at(10, 'half \ud83d'), at(15, 'd'), { kind: 'later', deep: [1.5, { a: null }] }, { kind: 5 }, null, 'text', 3])),
      stored('e', 19, 29, '{"no":"list"}'), stored('e', 29, 39, 'no json'), stored('e', 39, 49, Buffer.from('no brotli')), stored('e', 49, 59, halves.subarray(0, 9), { pieces: 2 }), stored('e', 49, 59, halves.subarray(9), { piece: 1, pieces: 2 }), stored('e', 59, 50, '[]'), stored('e', 69, 79, '[]', { pieces: 3 }),
      known('norows'), stored('nostate', 0, 9, '[]'), known('zero'), stored('zero', 0, 0, '[]'),
    ].join(';\n')],
    ...reads('e'), ['read', 'e', 10], ['read', 'e', 20], ['read', 'e', 61], ['read', 'e', 70], ...pages('e', [0, 1, 5, 9, 10, 15, 19, 20, 30, 40, 50, 55, 60, 79, 80, 500]), ['read', 'norows', ALL], ['read', 'nostate', ALL], ['read', 'zero', ALL], ...pages('norows', [1]), ...pages('nostate', [1]), ...pages('zero', [1]), ...pages('nobody', [1]),
    ['sql', 'DELETE FROM transcript_archive_rows WHERE row_start < 39'], ...pages('e', [0, 39, 45]),
  ], 5000],
  [[session('s1', 'c1'), ['file', C, turns(1), 1], ['archive', 's1'], ['read', 'c1', ALL], ['sql', 'DROP TABLE transcript_archive_rows'], ['archive', 's1'], ['sweep', 99], ['read', 'c1', ALL], ['page', 'c1', 'before', 9], ['close'], ['archive', 's1'], ['sweep', 99]], 5000],
  // The seventeenth conversation takes the place of the one read first.
  [[
    ['sql', several(17, (index) => [known(`e${index}`), stored(`e${index}`, 0, 9, JSON.stringify([at(0, `text ${index}`)]))]).flat().join(';\n')], ...several(16, (index): Step => ['read', `e${index}`, ALL]), ['read', 'e0', ALL], ['read', 'e16', ALL], ['read', 'e0', ALL], ['read', 'e0', ALL], ['read', 'e1', ALL], ['read', 'e1', ALL],
  ], 5000],
];

export default {
  archive: { call: archiving, inputs: cases, now: NOW, files: {} },
  'row-line-start': { call: archiveRowLineStart, inputs: [[0], [1], [300]] },
};
