// What the stand-ins below fixtures/stand-ins/ ask. It imports nothing, so that they can be loaded first.

/** An error's code, `''` for an error without one, `null` for a name that was found, or `throws`; and after how long. */
export type Lookup = [string | null, number];

export const outside = {
  isShuttingDown: false,
  offline: false as boolean | 'throws',
  lookups: [[null, 0]] as Lookup[],
  report: (..._values: unknown[]): void => undefined,
};
