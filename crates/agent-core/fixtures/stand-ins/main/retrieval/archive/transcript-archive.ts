/** An archive that holds what a recording put in it. The real one is the search worker's, another crate. */
import type { TranscriptEntry, TranscriptPageDirection } from '../../../../../../../src/shared/types';

export interface ArchivedConversation { entries: TranscriptEntry[]; omittedBytes: number; totalBytes: number }

export interface ArchivedRow { start: number; end: number; entries: TranscriptEntry[] }
/** `rows` is the whole conversation, and `tail` how many of its last rows a read of its end gives. */
export interface Archived { revision: number; rows: ArchivedRow[]; tail: number; fails?: boolean }

export const archives = new Map<string, Archived>();
const reads = new Map<Archived, ArchivedConversation>();

/** The rows of a recording start at a line already. */
export const archiveRowLineStart = (rowStart: number): number => rowStart;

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
  const row = direction === 'before' ? rows.filter(({ start }) => start < position).pop() : rows.find(({ end }) => end > position);
  if (!row) return null;
  return { entries: row.entries, revision, startPosition: row.start, endPosition: row.end, totalPosition: rows[rows.length - 1].end, reachedStart: row === rows[0] };
}
