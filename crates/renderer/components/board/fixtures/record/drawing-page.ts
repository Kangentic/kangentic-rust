/**
 * The page the scenarios are drawn in. The recorder of the hooks puts a page of its own in its place while it loads, so
 * import this before that one.
 */
import '../../../../../../scripts/port-record-page';

const globals = globalThis as unknown as Record<string, unknown>;
const now = (): Record<string, unknown> => Object.fromEntries(['window', 'electronAPI', 'location', 'addEventListener', 'removeEventListener'].map((name) => [name, globals[name]]));
const drawingPage = now();

/** Puts the page of the drawings back, and gives the one that was there. */
export function backToDrawings(): Record<string, unknown> {
  const other = now();
  Object.assign(globals, drawingPage);
  return other;
}
