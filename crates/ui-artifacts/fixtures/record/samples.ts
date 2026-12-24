// Artifacts, links and sessions that more than one recording uses.
import type { LocalArtifact, LocalArtifactOriginal, TaskArtifact } from '../../../../src/shared/types';

const savedAt = '2026-12-01T10:00:00.000Z';

/** The same value with its keys in the order of the alphabet, for an object whose key order nobody sees. */
export const sorted = (value: unknown): unknown => {
  if (Array.isArray(value)) return value.map(sorted);
  if (typeof value !== 'object' || value === null) return value;
  return Object.fromEntries(Object.entries(value).sort(([left], [right]) => (left < right ? -1 : 1)).map(([key, member]) => [key, sorted(member)]));
};

export const original = (fields: Partial<LocalArtifactOriginal> = {}): LocalArtifactOriginal => ({ kind: 'image', file: 'sketch.png', bytes: 40, savedAt, ...fields });

export const artifact = (versions: number[], fields: Partial<LocalArtifact> = {}): LocalArtifact => ({
  id: 'art-1', taskId: 'task-1', name: 'Pricing page', kind: 'page', original: original(),
  versions: versions.map((number) => ({ number, savedAt, bytes: number * 100, ...(number === 2 ? { prompt: ['Bluer'], promptFrom: ['owner'] } : {}) })),
  nextVersion: Math.max(0, ...versions) + 1, createdAt: savedAt, updatedAt: savedAt, ...fields,
}) as LocalArtifact;

export const link = (url: string, fields: Partial<TaskArtifact> = {}): TaskArtifact => ({ url, name: null, source: 'user', added_at: savedAt, ...fields }) as TaskArtifact;
