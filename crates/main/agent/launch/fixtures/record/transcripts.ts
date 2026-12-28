import { countNewlinesBefore, listMostRecentDirs, listMostRecentFiles, parseJsonlRecords, readHeadBytes, readJsonlWindow, readTailBytes, readWholeFile, SESSION_SCAN_HEAD_BYTES } from '../../../../../../src/main/agent/shared/history-scan';
import { decodeJsonlCursor, encodeJsonlCursor, jsonlEarlierHistory, PAGE_READ_BUDGET_MS, readJsonlHistoryPage, splitJsonlLines, stampOrigin } from '../../../../../../src/main/agent/shared/jsonl-history-page';
import type { JsonlLine } from '../../../../../../src/main/agent/shared/jsonl-history-page';
import { createSubmittedTextSubmissionVerifier } from '../../../../../../src/main/agent/shared/submitted-text-verifier';
import type { UserTurnRecord } from '../../../../../../src/main/agent/shared/submitted-text-verifier';
import { addToolCall, createToolCallCursorStore, resultTokensInWindow, TOOL_CALL_READ_CHUNK_BYTES, toolCallTimestampMs, toolCountsInWindow } from '../../../../../../src/main/agent/shared/tool-call-cursor';
import type { ToolCallEntry } from '../../../../../../src/main/agent/shared/tool-call-cursor';
import { clearTranscriptTailCache, readTranscriptTailLines, TAIL_BYTES, TAIL_CACHE_LIMIT } from '../../../../../../src/main/agent/shared/transcript-tail-cache';
import type { TranscriptPageReadRequest } from '../../../../../../src/main/agent/agent-adapter';
import type { SubmissionContext, TranscriptEntry } from '../../../../../../src/shared/types';

const FILE = '/s/a.jsonl';

interface RecordedFiles { files: Map<string, Buffer> }
const memory = () => (globalThis as unknown as { portRecordFiles: RecordedFiles }).portRecordFiles.files;

/** The recorder's files in memory have no `open`, inode or time of change. This adds them over the same files. */
const disk = { inode: 1, changedAt: Date.UTC(2026, 0, 1) };
const openInMemory = async (file: string) => {
  const bytes = memory().get(file);
  if (!bytes) throw Object.assign(new Error(`ENOENT: no such file or directory, open '${file}'`), { code: 'ENOENT' });
  return {
    stat: async () => ({ size: bytes.length }),
    read: async (buffer: Buffer, offset: number, length: number, position: number) => ({ bytesRead: bytes.copy(buffer, offset, position, position + length) }),
    close: async () => undefined,
  };
};
const onDisk = <Values extends unknown[], Result>(call: (...values: Values) => Promise<Result>) => async (...values: Values): Promise<Result> => {
  const utc = Date.UTC;
  disk.inode = 1;
  disk.changedAt = utc(2026, 0, 1);
  Object.defineProperty(Object.prototype, 'open', { configurable: true, value: openInMemory });
  Object.defineProperty(Object.prototype, 'ino', { configurable: true, get: () => disk.inode });
  Date.UTC = () => disk.changedAt;
  try {
    return await call(...values);
  } finally {
    Date.UTC = utc;
    Reflect.deleteProperty(Object.prototype, 'open');
    Reflect.deleteProperty(Object.prototype, 'ino');
  }
};

const oneFile = (text: string | null): Record<string, string> => (text === null ? {} : { [FILE]: text });

type Read = 'head' | 'tail' | 'whole';
const texts = ['', '\n', 'ABCDEFGHIJ', '111\n222\n333\n', '111\n222\n333', 'é漢🙂\n🙂漢é\n', '\uFEFFa\nb'];
const readAll = async (_text: string | null, reads: [Read, number][]) => {
  const answers: string[] = [];
  for (const [kind, bytes] of reads) {
    answers.push(kind === 'head' ? await readHeadBytes(FILE, bytes) : kind === 'tail' ? await readTailBytes(FILE, bytes) : await readWholeFile(FILE));
  }
  return answers;
};
const lengths = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 100];
const reads: [Read, number][] = [...lengths.flatMap((length): [Read, number][] => [['head', length], ['tail', length]]), ['whole', 0]];

interface WindowOptions { startByte?: number; maxBytes: number; countOmittedLines?: boolean }
const windowTexts = ['', '\n', 'one\n\ntwo\r\nthree\n\n', 'one\ntwo', 'a\né漢🙂🙂🙂漢é\n\nlast\n', `short\n${'z'.repeat(40)}\nafter\nend\n`];
const windowOptions: WindowOptions[] = [
  ...[0, 1, 3, 5, 9, 14, 30, 500].map((maxBytes) => ({ maxBytes, countOmittedLines: true })),
  { maxBytes: 5 },
  ...Array.from({ length: 36 }, (_, startByte) => ({ startByte, maxBytes: 12, countOmittedLines: startByte % 2 === 0 })),
  { startByte: 60, maxBytes: 12, countOmittedLines: true },
];
const windows = async (_text: string | null, options: WindowOptions[]) => {
  const answers = [];
  for (const option of options) answers.push(await readJsonlWindow(FILE, option));
  return answers;
};
const newlines = async (_text: string | null, ends: number[]) => {
  const counts = [];
  for (const end of ends) counts.push(await countNewlinesBefore(FILE, end));
  return counts;
};

/** One entry for each line, named by its number. A line that starts with a dash yields none. */
const numbered = (lines: JsonlLine[]): TranscriptEntry[] => {
  const entries: TranscriptEntry[] = [];
  for (const line of lines) {
    const before = entries.length;
    if (line.text !== '' && !line.text.startsWith('-')) entries.push({ kind: 'user', uuid: `line-${line.line}`, ts: 0, text: line.text.slice(0, 12) });
    stampOrigin(entries, before, 'c-1', line.byte);
  }
  return entries;
};
interface PageRequest extends TranscriptPageReadRequest { countLines?: boolean; clockStep?: number }
const pages = async (_text: string | null, requests: PageRequest[]) => {
  const now = Date.now;
  const answers = [];
  for (const { countLines = true, clockStep = 0, ...request } of requests) {
    const parsed: (number | null)[] = [];
    let clock = 0;
    Date.now = () => (clock += clockStep);
    try {
      const answer = await readJsonlHistoryPage({
        filePath: FILE,
        request,
        countLines,
        parseLines: (lines) => {
          parsed.push(lines.length > 0 ? lines[0].line : -1);
          return numbered(lines);
        },
      });
      answers.push({ answer, parsed });
    } finally {
      Date.now = now;
    }
  }
  return answers;
};
const row = (index: number, extra = '') => `row ${index} ${'é漢'.repeat(index % 4)}${extra}`;
const plain = `${Array.from({ length: 24 }, (_, index) => row(index)).join('\n')}\n`;
const oversized = `${Array.from({ length: 24 }, (_, index) => row(index, index === 10 ? 'x'.repeat(300) : '')).join('\n')}\n`;
const endsOversized = `${Array.from({ length: 6 }, (_, index) => row(index, index === 5 || index === 0 ? 'x'.repeat(200) : '')).join('\n')}\n`;
const quiet = `${Array.from({ length: 60 }, (_, index) => (index % 29 === 0 ? row(index) : `- quiet ${index}`)).join('\n')}\n`;
const startsOf = (text: string) => {
  const starts = [0];
  Buffer.from(text).forEach((byte, index) => { if (byte === 0x0a) starts.push(index + 1); });
  return starts;
};
const PAGE = 80;
const pageRequests = (text: string): PageRequest[] => {
  const starts = startsOf(text);
  const size = Buffer.byteLength(text);
  const cursors = starts.map((byte, line) => ({ byte, line }));
  return [
    ...cursors.flatMap(({ byte, line }): PageRequest[] => [
      { direction: 'before', cursor: `j:${byte}:${line}`, maxBytes: PAGE },
      { direction: 'after', cursor: `j:${byte}:${line}`, maxBytes: PAGE },
    ]),
    ...cursors.filter(({ line }) => line % 5 === 0).flatMap(({ byte }): PageRequest[] => [
      { direction: 'before', cursor: `j:${byte}`, maxBytes: PAGE },
      { direction: 'after', cursor: `j:${byte}`, maxBytes: PAGE },
      { direction: 'before', cursor: `j:${byte}`, maxBytes: PAGE, countLines: false },
      { direction: 'after', cursor: `j:${byte}:7`, maxBytes: PAGE, countLines: false },
      { direction: 'after', cursor: `j:${byte}:7`, maxBytes: PAGE, probe: true },
      { direction: 'after', cursor: `j:${byte}`, maxBytes: PAGE, untilPosition: starts[12] ?? size },
      { direction: 'before', cursor: `j:${byte}`, maxBytes: PAGE, untilPosition: starts[12] ?? size },
      { direction: 'after', cursor: `j:${byte + 2}`, maxBytes: PAGE },
      { direction: 'before', cursor: `j:${byte + 2}`, maxBytes: PAGE },
    ]),
    ...Array.from({ length: 15 }, (_, index): PageRequest => ({ direction: 'around', position: Math.floor((size * index) / 14), maxBytes: PAGE })),
    { direction: 'around', maxBytes: PAGE },
    { direction: 'around', position: size + 50, maxBytes: 0 },
    { direction: 'around', position: 90, maxBytes: PAGE, probe: true },
    { direction: 'around', position: 90, maxBytes: PAGE, untilPosition: starts[4] ?? size },
    { direction: 'around', position: 0, maxBytes: 1, clockStep: 1_000 },
    { direction: 'before', cursor: `j:${size}`, maxBytes: 1, clockStep: 1_000 },
    ...[undefined, '', 'j:', 'j:x', 'k:1', 'j:1:', 'j:1:2:3', 'j: 1', `j:${size + 1}`, 'j:99999999999999999999'].flatMap((cursor): PageRequest[] => [
      { direction: 'before', cursor, maxBytes: PAGE },
      { direction: 'after', cursor, maxBytes: PAGE },
    ]),
    { direction: 'after', cursor: 'j:0', maxBytes: PAGE, sourceToken: 'jsonl:other' },
    { direction: 'after', cursor: 'j:0', maxBytes: PAGE, sourceToken: '' },
  ];
};

/** Two records: a call `{ id, name, ts }` and a result `{ result, tokens }`. Every other line is ignored. */
type Step =
  | { write: string; changedAt?: number; inode?: number }
  | { append: string; changedAt?: number }
  | { read: [number | null, number | null] }
  | { remove: true };
const isRecord = (value: unknown): value is Record<string, unknown> => typeof value === 'object' && value !== null;
const toolCalls = async (steps: Step[]) => {
  const applied: string[] = [];
  const store = createToolCallCursorStore<ToolCallEntry>((cursor, line) => {
    applied.push(line);
    let record: unknown;
    try {
      record = JSON.parse(line);
    } catch {
      return;
    }
    if (!isRecord(record)) return;
    if (typeof record.result === 'string') {
      const call = cursor.callById.get(record.result);
      if (call) call.resultTokens = Number(record.tokens);
    } else {
      addToolCall(cursor, String(record.id), { timestampMs: toolCallTimestampMs(record.ts), toolName: String(record.name), resultTokens: undefined });
    }
  });
  const answers = [];
  for (const step of steps) {
    if ('read' in step) {
      const [since, until] = step.read;
      const seen = await store.read(FILE, (cursor) => ({ offset: cursor.offset, counts: toolCountsInWindow(cursor, since, until), tokens: resultTokensInWindow(cursor, since, until) }));
      answers.push({ seen, applied: applied.splice(0) });
    } else if ('remove' in step) {
      memory().delete(FILE);
    } else {
      const text = 'write' in step ? step.write : `${memory().get(FILE)?.toString() ?? ''}${step.append}`;
      memory().set(FILE, Buffer.from(text));
      if (step.changedAt !== undefined) disk.changedAt = step.changedAt;
      if ('inode' in step && step.inode !== undefined) disk.inode = step.inode;
    }
  }
  return answers;
};
const call = (id: string, name: string, second: number | null) => `${JSON.stringify({ id, name, ...(second === null ? {} : { ts: `2026-01-01T00:00:${String(second).padStart(2, '0')}.000Z` }) })}\n`;
const result = (id: string, tokens: number) => `${JSON.stringify({ result: id, tokens })}\n`;
const all: Step = { read: [null, null] };
const second = (value: number) => Date.UTC(2026, 0, 1, 0, 0, value);
const firstCalls = call('a', 'Read', 1) + call('b', 'Bash', 2) + call('c', 'Read', 3) + call('', 'Grep', null) + call('a', 'Again', 9);
const stepLists: Step[][] = [
  [all],
  [{ write: firstCalls }, all, all, { append: result('a', 5) + result('x', 1) + result('c', 7) }, all, { append: call('d', 'Read', 4) }, all],
  [{ write: firstCalls + result('a', 5) + result('b', 0) }, ...[[second(2), null], [null, second(2)], [second(2), second(3)], [second(20), second(30)], [second(20), null]].map(([since, until]): Step => ({ read: [since, until] }))],
  [{ write: '' }, all, { append: '{"id":"a"' }, all, { append: ',"name":"Read"}' }, all, { append: '\n' }, all, { append: call('b', 'Bash', 1) }, all],
  [{ write: `\n\n${call('a', 'Read', 1)}\n\r\nno json\n` }, all],
  [{ write: firstCalls }, all, { write: call('z', 'Edit', 1) }, all],
  [{ write: firstCalls }, all, { write: call('z', 'Edit', 1).repeat(2) + firstCalls }, all],
  [{ write: firstCalls, changedAt: 5_000 }, all, { append: call('d', 'Edit', 4), changedAt: 4_000 }, all],
  [{ write: firstCalls, changedAt: 5_000 }, all, { append: '', changedAt: 6_000 }, all],
  [{ write: firstCalls, inode: 1 }, all, { write: firstCalls, inode: 2 }, all],
  [{ write: firstCalls }, all, { remove: true }, all, { write: firstCalls }, all],
  [{ write: `${call('k', '漢字🙂', 1)}${call('l', 'é', 2)}` }, all],
];

/** `same` changes the text and keeps its size and time, so only a held end answers with the old text. */
type TailStep = { path: string; write?: string; lines?: [number, number]; changedAt?: number };
const tails = async (steps: TailStep[]) => {
  clearTranscriptTailCache();
  const answers = [];
  for (const { path, write, lines, changedAt } of steps) {
    if (changedAt !== undefined) disk.changedAt = changedAt;
    if (write !== undefined) memory().set(path, Buffer.from(write));
    if (lines) memory().set(path, Buffer.from(`${'é'.repeat(lines[1])}\n`.repeat(lines[0])));
    const read = await readTranscriptTailLines(path);
    answers.push(read && (read.length > 20 ? { count: read.length, first: read[0].length, last: read[read.length - 1] } : read));
  }
  for (const { path, lines } of steps) if (lines) memory().delete(path);
  return answers;
};
const many = (count: number): TailStep[] => Array.from({ length: count }, (_, index) => ({ path: `/s/${index}`, write: 'old' }));
const tailSteps: TailStep[][] = [
  [{ path: '/s/none' }, { path: '/s/a', write: '' }, { path: '/s/b', write: 'a\r\nb\n\r\nc\rd\r' }, { path: '/s/c', write: '\n' }],
  [{ path: '/s/a', write: 'old' }, { path: '/s/a', write: 'new' }, { path: '/s/a', changedAt: 1 }, { path: '/s/a', write: 'newer' }],
  [{ path: '/s/a', lines: [1_000, 200] }, { path: '/s/b', lines: [1, 200_000] }],
  [...many(TAIL_CACHE_LIMIT), { path: '/s/0', write: 'new' }, { path: '/s/more', write: 'old' }, { path: '/s/0', write: 'two' }, { path: '/s/1', write: 'new' }],
];

const SENT = 10_000;
const turn = (text: string, timestampMs: number | null = SENT) => JSON.stringify({ text, timestampMs });
const context = (more: Partial<Extract<SubmissionContext, { type: 'command-injection' }>> = {}): SubmissionContext => ({ type: 'command-injection', text: '/review', agentSessionId: 'a', cwd: '/s', sentAt: SENT, mode: 'submitted', ...more });
const extract = (line: string): UserTurnRecord | null => {
  const record = JSON.parse(line) as UserTurnRecord & { role?: string };
  return record.role === 'agent' ? null : record;
};
const verify = async (_text: string | null, asked: SubmissionContext) => {
  clearTranscriptTailCache();
  const seen: unknown[] = [];
  const isSubmitted = createSubmittedTextSubmissionVerifier({
    resolvePath: (agentSessionId, cwd, place) => {
      seen.push([agentSessionId, cwd, place === null]);
      return agentSessionId === 'nowhere' ? null : `${cwd}/${agentSessionId}.jsonl`;
    },
    extractUserTurn: extract,
  });
  return { submitted: await isSubmitted(asked), seen };
};
const verified = (lines: string[], asked: SubmissionContext = context()): [string, SubmissionContext] => [lines.join('\n'), asked];

interface Listed { names: string[]; subpath?: string }
const rankedFiles = { '/s/a/x': '', '/s/b/chats/y': '', '/s/c/chats/z': '', '/s/one.jsonl': '', '/s/two.jsonl': '', '/s/three.txt': '' };
const listed = async (folder: string, count: number, options: Listed) => ({
  folders: await listMostRecentDirs(folder, count, options.subpath === undefined ? {} : { mtimeSubpath: options.subpath, requireMtimeSubpath: options.names.includes('required') }),
  files: await listMostRecentFiles(folder, (name) => name.endsWith('.jsonl'), count),
});

export default {
  'session-scan-head-bytes': { call: () => SESSION_SCAN_HEAD_BYTES, inputs: [[]] },
  'read-parts': { files: oneFile, call: onDisk(readAll), inputs: [null, ...texts].map((text) => [text, reads]) },
  'read-jsonl-window': { files: oneFile, call: onDisk(windows), inputs: [null, ...windowTexts].map((text) => [text, windowOptions]) },
  'count-newlines-before': { files: oneFile, call: onDisk(newlines), inputs: [null, '', 'a\n\nb\n'].map((text) => [text, [0, 1, 2, 3, 4, 5, 9]]) },
  'parse-jsonl-records': {
    call: parseJsonlRecords,
    inputs: ['', '\n', '{"a":1}\n\nnot json\n{"b":2}\n', '42\n"hello"\n[1,2]\nnull\n{"ok":true}\n', '{"a":1}\n{"b":2}\n{"trunc":', '{"a":1}', ' {"a":1}\r\n\uFEFF{"b":2}\n{"c":"\\ud83d"}'].flatMap((text) => [[text, false], [text, true]]),
  },
  'list-most-recent': {
    files: rankedFiles,
    platform: 'darwin',
    call: listed,
    inputs: [['/s', 10, { names: [] }], ['/s', 1, { names: [] }], ['/s', 10, { names: [], subpath: 'chats' }], ['/s', 10, { names: ['required'], subpath: 'chats' }], ['/none', 5, { names: [] }]],
  },
  'encode-jsonl-cursor': { call: encodeJsonlCursor, inputs: [[{ byte: 0, line: null }], [{ byte: 12, line: 0 }], [{ byte: 12, line: 7 }]] },
  'decode-jsonl-cursor': { call: decodeJsonlCursor, inputs: ['', 'j:', 'j:0', 'j:12:7', 'j:012:07', 'j:1:', 'j::1', 'j:1:2:3', 'j:-1', 'J:1', ' j:1', 'j:1 ', 'j:1.5', 'j:١'].map((text) => [text]) },
  'split-jsonl-lines': { call: splitJsonlLines, inputs: ['', '\n', 'a', 'a\n', 'a\r\n\r\nb', 'é漢🙂\n\nx\r\r\n'].flatMap((text) => [[text, 10, 3], [text, 0, null]]) },
  'jsonl-earlier-history': { call: jsonlEarlierHistory, inputs: [['c-1', { startByte: 9, omittedLineCount: 2 }, true], ['c-1', { startByte: 9, omittedLineCount: 2 }, false]] },
  'page-read-budget-ms': { call: () => PAGE_READ_BUDGET_MS, inputs: [[]] },
  'read-jsonl-history-page': {
    files: oneFile,
    call: onDisk(pages),
    inputs: [
      [null, [{ direction: 'after', cursor: 'j:0', maxBytes: 10 }]],
      ...['', plain, oversized, endsOversized, quiet, plain.replaceAll('\n', '\r\n'), plain.slice(0, -4), 'x'.repeat(500)].map((text) => [text, pageRequests(text)]),
    ],
  },
  'tool-call-read-chunk-bytes': { call: () => TOOL_CALL_READ_CHUNK_BYTES, inputs: [[]] },
  'tool-call-timestamp-ms': { call: toolCallTimestampMs, timeZone: 'America/New_York', inputs: [[undefined], [null], [5], [''], ['no'], ['2026-01-01T00:00:00.123Z'], ['2026-01-01T00:00:00'], ['2026-01-01'], ['2026-07-01T00:00:00+02:00']] },
  'tool-call-cursors': { files: () => ({}), call: onDisk(toolCalls), inputs: stepLists.map((steps) => [steps]) },
  'transcript-tail-limits': { call: () => [TAIL_BYTES, TAIL_CACHE_LIMIT], inputs: [[]] },
  'read-transcript-tail-lines': { files: () => ({}), call: onDisk(tails), inputs: tailSteps.map((steps) => [steps]) },
  'submitted-text': {
    files: (text: string | null) => (text === null ? {} : { '/s/a.jsonl': text }),
    now: '2026-01-01T00:00:00.000Z',
    call: onDisk(verify),
    inputs: [
      [null, context()],
      verified([turn('/review')]),
      verified([turn(' /review\n')], context({ text: '\uFEFF/review  ' })),
      verified([turn('instead can we/review')]),
      verified([turn('/review', SENT - 50)]),
      verified([turn('/review', SENT - 51)]),
      verified([turn('/review', null)]),
      verified([turn('/review'), turn('other'), '', 'half {']),
      verified([turn('/review'), turn('other', SENT - 51)]),
      verified([turn('/review'), JSON.stringify({ role: 'agent', text: 'x', timestampMs: 0 })]),
      verified([turn('')], context({ text: '  ' })),
      verified([turn('/review')], context({ mode: 'command-match' })),
      verified([turn('/review')], context({ agentSessionId: undefined })),
      verified([turn('/review')], context({ agentSessionId: '' })),
      verified([turn('/review')], context({ cwd: '' })),
      verified([turn('/review')], context({ cwd: undefined })),
      verified([turn('/review')], context({ agentSessionId: 'nowhere' })),
      verified([turn('/review', Date.UTC(2026, 0, 1))], context({ sentAt: undefined })),
      verified([turn('/review', Date.UTC(2026, 0, 1) - 51)], context({ sentAt: undefined })),
      verified([turn('/review')], { type: 'paste' }),
    ],
  },
};
