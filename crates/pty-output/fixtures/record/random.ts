/** Numbers from 0 up to `limit`, the same ones for a seed every time. */
export function numbers(seed: number): (limit: number) => number {
  let state = seed >>> 0;
  return (limit) => {
    state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
    return Math.floor((state / 2 ** 32) * limit);
  };
}

export const pick = <Item>(next: (limit: number) => number, items: readonly Item[]): Item => items[next(items.length)];
