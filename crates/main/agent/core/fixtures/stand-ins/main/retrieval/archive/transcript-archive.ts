/** An archive that holds what a recording put in it. The real one is the search worker's, another crate. */
import type { TranscriptEntry, TranscriptPageDirection } from '../../../../../../../../../src/shared/types';

export interface ArchivedConversation { entries: TranscriptEntry[]; omittedBytes: number; totalBytes: number }

export interface ArchivedRow { start: number; end: number; entries: TranscriptEntry[] }
/**
 * `rows` is the whole conversation, and `tail` how many of its last rows a read of its end gives. A row's `start` is
 * what its walk asked for: one byte before its first line, except for the first row.
 */
export interface Archived { revision: number; rows: ArchivedRow[]; tail: number; fails?: boolean }

export const archives = new Map<string, Archived>();
const reads = new Map<Archived, ArchivedConversation>();

/** Everything below follows the original of the same name, but for the database. */
export const archiveRowLineStart = (rowStart: number): number => (rowStart === 0 ? 0 : rowStart + 1);

function held(agentSessionId: string): Archived | undefined {
  const archived = archives.get(agentSessionId);
  if (archived?.fails) throw new Error('the archive is broken');
  return archived;
}

export async function readArchivedConversation(_db: unknown, agentSessionId: string): Promise<ArchivedConversation | null> {
  const archived = held(agentSessionId);
  if (!archived) return null;
  const known = reads.get(archived);
  if (known) return known;
  const rows = archived.rows.slice(-archived.tail);
  const read = { entries: rows.flatMap((row) => row.entries), omittedBytes: rows[0].start, totalBytes: archived.rows[archived.rows.length - 1].end };
  reads.set(archived, read);
  return read;
}

export async function readArchivedPage(_db: unknown, agentSessionId: string, direction: TranscriptPageDirection, position: number) {
  const archived = held(agentSessionId);
  if (!archived) return null;
  const { rows, revision } = archived;
  const totalPosition = rows[rows.length - 1].end;
  if (totalPosition <= 0) return null;
  let row = direction === 'after' ? rows.find(({ end }) => end >= position) : undefined;
  if (direction === 'before') row = rows.filter(({ start }) => archiveRowLineStart(start) < position).pop();
  if (direction === 'around') row = rows.filter(({ start }) => start <= position).pop() ?? rows[0];
  if (!row) return null;
  let startPosition = archiveRowLineStart(row.start);
  let endPosition = row.end >= totalPosition ? row.end : row.end + 1;
  if (direction === 'before') endPosition = Math.min(endPosition, position);
  if (direction === 'after') startPosition = Math.max(startPosition, position);
  return { entries: row.entries, revision, startPosition, endPosition, totalPosition, reachedStart: row.start === 0 };
}
