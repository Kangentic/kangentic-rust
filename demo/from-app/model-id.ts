/**
 * The parts of a model's id. A copy of the app's own functions.
 * `tests/unit/port-demo-parts.test.ts` holds it equal to the original.
 */

export interface ParsedModelId {
  id: string;
  /** The id without a trailing `[1m]` and without a trailing date. */
  baseId: string;
  isOneMillionVariant: boolean;
  /** The `YYYYMMDD` an id is pinned to, or null. */
  datedSnapshot: string | null;
}

const ONE_MILLION_SUFFIX = '[1m]';
const DATED_SUFFIX_PATTERN = /-(20\d{2})(\d{2})(\d{2})$/;

export function parseModelId(id: string): ParsedModelId {
  let remainder = id;
  let isOneMillionVariant = false;
  if (remainder.endsWith(ONE_MILLION_SUFFIX)) {
    isOneMillionVariant = true;
    remainder = remainder.slice(0, remainder.length - ONE_MILLION_SUFFIX.length);
  }
  let datedSnapshot: string | null = null;
  const datedMatch = DATED_SUFFIX_PATTERN.exec(remainder);
  if (datedMatch) {
    const month = Number(datedMatch[2]);
    const day = Number(datedMatch[3]);
    if (month >= 1 && month <= 12 && day >= 1 && day <= 31) {
      datedSnapshot = `${datedMatch[1]}${datedMatch[2]}${datedMatch[3]}`;
      remainder = remainder.slice(0, remainder.length - datedMatch[0].length);
    }
  }
  return { id, baseId: remainder, isOneMillionVariant, datedSnapshot };
}

/** A base id as its family and the numbers at its end: `claude-opus-4-8` is `claude-opus` and `[4, 8]`. */
export function parseModelFamily(baseId: string): { family: string; version: number[] } {
  const segments = baseId.split('-');
  let splitIndex = segments.length;
  while (splitIndex > 0 && /^\d+$/.test(segments[splitIndex - 1])) {
    splitIndex -= 1;
  }
  const version = segments.slice(splitIndex).map(Number);
  const family = segments.slice(0, splitIndex).join('-');
  return { family, version };
}
