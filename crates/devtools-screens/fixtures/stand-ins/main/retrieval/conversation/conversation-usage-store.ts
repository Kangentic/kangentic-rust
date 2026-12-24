// The turns belong to the search worker. What it is given is noted.
const world = globalThis as unknown as { graphNotes: unknown[] };

export class ConversationUsageStore {
  recordTurns(owner: unknown, turns: unknown[], now: string): void {
    world.graphNotes.push(['turns', owner, turns, now]);
  }
}
