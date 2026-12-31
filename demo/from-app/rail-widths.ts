/**
 * The widths of the app's window that the demo sizes its windows by, and the width a saved rail gets.
 * `tests/unit/port-demo-parts.test.ts` holds it equal to the original.
 */

/** The rail at the window's left edge. */
export const APP_RAIL_WIDTH_PX = 64;

/** The Command Terminal's own rail, folded. */
export const COMMAND_RAIL_COLLAPSED_WIDTH_PX = 37;

const COMMAND_RAIL_DEFAULT_WIDTH_PX = 300;
const COMMAND_RAIL_MIN_WIDTH_PX = 200;
const COMMAND_RAIL_MAX_WIDTH_PX = 400;

/** A saved width the drag could have produced, else the default. */
export function savedRailWidth(width: unknown): number {
  if (typeof width !== 'number' || !Number.isFinite(width)) return COMMAND_RAIL_DEFAULT_WIDTH_PX;
  return Math.min(COMMAND_RAIL_MAX_WIDTH_PX, Math.max(COMMAND_RAIL_MIN_WIDTH_PX, Math.round(width)));
}
