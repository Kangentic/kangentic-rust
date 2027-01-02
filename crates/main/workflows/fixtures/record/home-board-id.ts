// Imported before the original, because its library for ids keeps the function it finds while it loads.
import crypto from 'node:crypto';

const next = crypto.randomUUID;
/** How many ids this migration made. Nothing counts outside of one. */
let made: number | null = null;

crypto.randomUUID = ((...values: Parameters<typeof next>) => {
  if (made === null) return next(...values);
  made += 1;
  return made === 8 ? 'home-board' : next(...values);
}) as typeof next;
globalThis.crypto.randomUUID = crypto.randomUUID;

/**
 * Makes the tables of a project. An original that knows boards makes a home board after the seven columns. It gets a name
 * of its own, so that every other row has the number it has in 0.74.0.
 */
export function namingTheHomeBoard(migrate: () => void): void {
  made = 0;
  try {
    migrate();
  } finally {
    made = null;
  }
}
