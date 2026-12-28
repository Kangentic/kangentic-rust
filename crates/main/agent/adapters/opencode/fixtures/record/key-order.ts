// These objects are never saved as text, so the order of their keys cannot show. The shared types write one order,
// and the originals build them in several.
import type { SessionUsage, TranscriptEntry } from '../../../../../../../src/shared/types';

function inOrder<Value extends object>(value: Value, first: string[]): Value {
  const rank = (key: string) => (first.includes(key) ? first.indexOf(key) : first.length);
  return Object.fromEntries(Object.entries(value).sort(([left], [right]) => rank(left) - rank(right))) as Value;
}

/** The notice that something was left out. */
export const entriesInOrder = (entries: TranscriptEntry[]) => entries.map((entry) => (entry.kind === 'system' ? inOrder(entry, ['kind', 'uuid', 'ts', 'subtype', 'text']) : entry));

export const usageInOrder = (usage: Partial<SessionUsage> | null) => usage && inOrder(usage, ['cost', 'toolCallCount', 'model', 'sessionId']);
