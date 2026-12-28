// What the original answers for a page in a window of its own that is not minimized. It asks Electron for that window.
export type CaptureHoldOutcome = 'armed' | 'no_host' | 'skipped_hidden';
export type CaptureHostState = 'visible' | 'minimized' | 'hidden' | 'none';
export type HoldSettlement = 'settled' | 'none';

export function holdGuestRendering() {
  return { outcome: 'no_host', hostState: 'none', settlement: () => ({ host: 'none', guest: 'none' }), end: () => undefined };
}
