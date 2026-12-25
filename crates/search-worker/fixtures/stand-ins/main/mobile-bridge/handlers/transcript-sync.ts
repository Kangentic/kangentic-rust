// What a phone gets is the mobile bridge's to say. These name what they were asked with.
interface Conversation { revision: number; entries: unknown[] }

export const sliceTranscriptWindow = ({ revision, entries }: Conversation, beforeIndex?: number, limit?: number) => ({ revision, totalEntries: entries.length, before: beforeIndex ?? null, limit: limit ?? null });

export class TranscriptSync {
  private seen: number[] = [];

  seed({ revision }: Conversation): void { this.seen.push(revision); }

  diff({ revision, entries }: Conversation): unknown[] {
    this.seen.push(revision);
    return [{ mode: 'delta', seen: [...this.seen], totalEntries: entries.length }];
  }
}
