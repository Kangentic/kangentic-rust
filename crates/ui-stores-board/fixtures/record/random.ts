/** Random choices that are the same on every run, for long lists of steps nobody would write by hand. */
export interface Dice {
  one<Item>(items: readonly Item[]): Item;
  chance(part: number): boolean;
  number(below: number): number;
}

export function dice(seed: number): Dice {
  let state = seed;
  const next = (): number => {
    state = (state + 0x6d2b79f5) | 0;
    let mixed = Math.imul(state ^ (state >>> 15), 1 | state);
    mixed = (mixed + Math.imul(mixed ^ (mixed >>> 7), 61 | mixed)) ^ mixed;
    return ((mixed ^ (mixed >>> 14)) >>> 0) / 4294967296;
  };
  const number = (below: number): number => Math.floor(next() * below);
  return { number, chance: (part) => next() < part, one: (items) => items[number(items.length)] };
}
