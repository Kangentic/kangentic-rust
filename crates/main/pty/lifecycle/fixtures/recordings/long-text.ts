/** `<x*8000>` stands for 8000 times `x`, so a recording of a long command stays short. */
export const expand = (text: string): string => text.replace(/<([^<>*]+)\*(\d+)>/g, (_all, unit: string, count: string) => unit.repeat(Number(count)));

/** Writes a run of 100 or more of one filler character the short way again. */
export const fold = (text: string): string => text.replace(/x{100,}|é{100,}|日{100,}/g, (run) => `<${run[0]}*${run.length}>`);

/** `fold` in every text of a value. */
export const foldAll = (value: unknown): unknown => {
  if (typeof value === 'string') return fold(value);
  if (Array.isArray(value)) return value.map(foldAll);
  if (value !== null && typeof value === 'object') return Object.fromEntries(Object.entries(value).map(([key, member]) => [key, foldAll(member)]));
  return value;
};
