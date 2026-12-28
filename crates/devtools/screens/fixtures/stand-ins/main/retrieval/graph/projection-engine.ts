// The knowledge graph belongs to the search worker. What it is asked is noted, and what it answers is the case's.
type Projection = { nodes: unknown[]; edges: unknown[] };
const world = globalThis as unknown as { graphNotes: unknown[]; graphAnswer: Projection | null };

export async function runProjectionPass({ modelTag, dimensions, dutyCycle }: { modelTag: string; dimensions: number; dutyCycle: number }) {
  world.graphNotes.push(['run', modelTag, dimensions, dutyCycle]);
  return world.graphAnswer && { projection: world.graphAnswer, counts: {} };
}

export function writeProjectionCache(_store: unknown, projection: Projection): void {
  world.graphNotes.push(['cache', projection.nodes.length, projection.edges.length]);
}
