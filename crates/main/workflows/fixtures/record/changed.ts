// The recordings whose answers name a task's board since 0.74.0. `newer/record.ts` has them, recorded from the later original.
const CHANGED = ['format-workflow', 'format-waits', 'workflow-view', 'screen-details', 'screen-links', 'screen-steps', 'service-deletes'];

type Recordings = Record<string, unknown>;
const where = (recordings: Recordings, isWanted: (name: string) => boolean): Recordings => Object.fromEntries(Object.entries(recordings).filter(([name]) => isWanted(name)));

export const without = (recordings: Recordings): Recordings => where(recordings, (name) => !CHANGED.includes(name));
export const changed = (recordings: Recordings): Recordings => where(recordings, (name) => CHANGED.includes(name));
