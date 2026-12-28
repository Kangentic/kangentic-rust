// Agents whose files are in memory and whose lines are entries already. The Rust tests have the same ones.
import fs from 'node:fs';
import { archiveRowLineStart } from '../../../../../../src/main/retrieval/archive/transcript-archive';

type Json = unknown;
type Place = { kind: string; distro?: string } | null;

const line = (entry: Json) => JSON.stringify(entry);
export const user = (index: number, text = `Question ${index}: café?`) => line({ kind: 'user', uuid: `u${index}`, ts: index, text });
export const assistant = (index: number, message = `m${index}`) => line({ message, kind: 'assistant', uuid: `a${index}`, ts: index, model: 'opus', usage: { inputTokens: index, outputTokens: 1, cacheCreationInputTokens: 0, cacheReadInputTokens: 0 }, blocks: [{ type: 'text', text: `Answer ${index} 😀` }] });
export const calls = (index: number, tools: [name: string, input: Json][], message = `m${index}`) => line({ message, kind: 'assistant', uuid: `a${index}`, ts: index, model: 'opus', usage: { inputTokens: index, outputTokens: 1, cacheCreationInputTokens: 0, cacheReadInputTokens: 0 }, blocks: tools.map(([name, input], place) => ({ type: 'tool_use', id: `call-${index}-${place}`, name, input })) });
export const note = (subtype: string) => line({ kind: 'system', uuid: subtype, ts: 1, subtype, text: subtype });
export const turns = (count: number, from = 0) => Array.from({ length: count }, (_, index) => `${user(from + index)}\n${assistant(from + index, `m${Math.floor((from + index) / 2)}`)}\n`).join('');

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
  // One that is stuck never says that it read the end.
  const isAtEnd = (stop === total && !conversationId.startsWith('stuck')) || end < 0;
  return { entries, nextByteOffset: isAtEnd ? total : end, totalBytes: total };
}

/** The files, the agents, and what both were asked. */
export function agentsWorld() {
  const files = new Map<string, { bytes: Buffer; mtimeMs: number }>();
  const asked: Json[] = [];
  const file = (path: string) => { const found = files.get(path); if (!found) throw new Error('ENOENT'); return found; };
  const stat = (path: string) => ({ size: file(path).bytes.length, mtimeMs: file(path).mtimeMs });
  Object.assign(fs.promises, {
    stat: async (path: string) => stat(path),
    open: async (path: string) => {
      const { bytes } = file(path);
      return {
        read: async (buffer: Buffer, offset: number, length: number, position: number) => ({ bytesRead: bytes.copy(buffer, offset, position, position + length) }),
        close: async () => undefined,
      };
    },
  });

  const pathOf = (id: string, reported: string | null | undefined) => reported || `/t/${id}.jsonl`;
  const locateSessionHistoryFile = async (id: string, cwd: string, place: Place, reported: string | null) => {
    asked.push(['locate', id, cwd, place?.kind ?? null, reported]);
    if (id === 'broken') throw new Error('no home');
    if (id === 'blank') return '';
    if (id === 'moved') return '/t/moved-from.jsonl';
    if (reported) return reported;
    return files.has(`/t/${id}.jsonl`) || id === 'vanished' ? `/t/${id}.jsonl` : null;
  };
  const parseTranscriptWindow = async (id: string, _cwd: string, start: number, maximum: number, seen = new Set<string>(), _place?: Place, reported?: string | null) => {
    asked.push(['window', id, start, maximum, [...seen]]);
    const path = pathOf(id, reported);
    const found = files.get(path);
    return found ? { ...windowOf(found.bytes, id, start, maximum, seen), sourcePath: path } : { entries: [], nextByteOffset: 0, totalBytes: 0, sourcePath: null };
  };
  const parseTranscript = async (id: string, _cwd: string, place?: Place, reported?: string | null) => {
    asked.push(['parse', id, place?.kind ?? null, reported ?? null]);
    const path = pathOf(id, reported);
    const found = files.get(path);
    return found ? { entries: windowOf(found.bytes, id, 0, found.bytes.length, new Set()).entries, sourcePath: path } : { entries: [], sourcePath: null };
  };
  // The subagents of a conversation are one more file beside it.
  const statSubagentTranscripts = (id: string, _cwd: string, place: Place, reported: string | null) => {
    asked.push(['stats', id, place?.kind ?? null, reported]);
    const found = files.get(`${pathOf(id, reported)}.subagents`);
    return found ? { fileCount: 1, totalSize: found.bytes.length, maxMtimeMs: found.mtimeMs } : null;
  };
  const parseSubagentUsage = async (id: string, _cwd: string, place: Place, reported: string | null) => {
    asked.push(['subagents', id, place?.kind ?? null, reported]);
    const found = files.get(`${pathOf(id, reported)}.subagents`);
    if (!found) return { directoryPresent: false, complete: true, sourcePath: '', turns: [], spawnLinks: [] };
    if (found.bytes.toString() === 'THROW') throw new Error('bad subagents');
    return { directoryPresent: true, sourcePath: '', ...JSON.parse(found.bytes.toString()) as object };
  };
  // Messages typed while a turn ran are one more file beside it.
  const readQueuedUserMessages = async (id: string, _cwd: string, startByte: number, place: Place, reported: string | null) => {
    asked.push(['queued', id, startByte, place?.kind ?? null, reported]);
    const found = files.get(`${pathOf(id, reported)}.queued`);
    return found ? JSON.parse(found.bytes.toString()) as Json : [];
  };
  // The whole conversation is one page.
  const readTranscriptPage = async (id: string, _cwd: string, request: Record<string, Json>, place: Place, reported: string | null) => {
    asked.push(['page', id, ...['direction', 'cursor', 'position', 'untilPosition', 'maxBytes', 'sourceToken'].map((name) => request[name] ?? null), request.probe === true, place?.kind ?? null, reported]);
    const found = files.get(pathOf(id, reported));
    if (!found) return { status: 'unavailable', reason: 'file_missing' };
    if (request.sourceToken !== undefined && request.sourceToken !== 'whole:1') return { status: 'reset' };
    const { entries, totalBytes } = windowOf(found.bytes, id, 0, found.bytes.length, new Set());
    return { status: 'ok', page: { sourceToken: 'whole:1', startCursor: 'start', endCursor: 'end', startPosition: 0, endPosition: totalBytes, totalPosition: totalBytes, reachedStart: true, reachedEnd: true, entries } };
  };
  // What one run used. Only the conversation `used` says so.
  type Run = Record<string, Json> & { place?: Place };
  const ofRun = (name: string, answer: Json) => async ({ transcriptPath, agentSessionId, cwd, place, ...rest }: Run) => {
    asked.push([name, transcriptPath ?? null, agentSessionId ?? null, cwd ?? null, place?.kind ?? null, rest.sinceMs ?? null, rest.untilMs ?? null, rest.toolUseId ?? null]);
    if (agentSessionId === 'broken') throw new Error('no home');
    return agentSessionId === 'used' ? answer : null;
  };
  // The servers of one agent. It says so when it knows some, and when it knows none any more.
  let servers = 0;
  const remoteExecution = { adoptTargets: (targets: Json[]) => { if (targets.length + servers > 0) asked.push(['servers', targets]); servers = targets.length; } };
  const adapters = [
    {
      name: 'claude', sessionType: 'claude_agent', displayName: 'Claude Code', subagentSpawnToolName: ['Task', 'Agent'],
      locateSessionHistoryFile, parseTranscriptWindow, parseTranscript, statSubagentTranscripts, parseSubagentUsage,
      readQueuedUserMessages,
      fileChangeTools: [{ tool: 'Edit', pathField: 'file_path' }],
      transcriptUsage: ofRun('usage', { inputTokens: 3, outputTokens: 4 }),
      transcriptToolCounts: ofRun('counts', { toolCallCount: 1, toolBreakdown: [] }),
      transcriptToolResultTokens: ofRun('tokens', { Read: 12.5 }),
      transcriptToolResultsWritten: ofRun('written', true),
    },
    { name: 'whole', sessionType: 'whole_agent', displayName: 'The whole', locateSessionHistoryFile, parseTranscript, readTranscriptPage, remoteExecution },
    { name: 'aider', sessionType: 'aider', displayName: 'Aider', locateSessionHistoryFile },
  ];
  return {
    files,
    stat,
    asked,
    adapters,
    bySessionType: (type: string) => adapters.find((adapter) => adapter.sessionType === type),
    byName: (name: string) => adapters.find((adapter) => adapter.name === name),
    /** Another distro would have to be started. */
    mayReadPlace: async (place: Place) => { asked.push(['place', place?.kind ?? null]); return place?.kind !== 'wsl' || place.distro !== 'Stopped'; },
    steps: {
      file: (path: string, text: string | null, mtimeMs: number) => { if (text === null) files.delete(path); else files.set(path, { bytes: Buffer.from(text), mtimeMs }); return null; },
      append: (path: string, text: string, mtimeMs: number) => { files.set(path, { bytes: Buffer.concat([file(path).bytes, Buffer.from(text)]), mtimeMs }); return null; },
    },
  };
}
