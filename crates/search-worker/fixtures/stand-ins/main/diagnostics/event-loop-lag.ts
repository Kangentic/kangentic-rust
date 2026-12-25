// Tells the recording what was timed. Its clock then moves on, so the rests of a pass have a length.
type Listener = (label: string) => void;
let listener: Listener | null = null;

export function onTimedWork(next: Listener | null): void {
  listener = next;
}

/** Every write then counts as part of the work around it. */
export const isTimingSyncWork = () => true;
export const recordSyncSpan = () => undefined;
/** For methods a production build does not have. */
export const getSyncWorkByLabel = () => ({});

export function timeSyncWork<Value>(label: string, work: () => Value): Value {
  try {
    return work();
  } finally {
    listener?.(label);
  }
}
