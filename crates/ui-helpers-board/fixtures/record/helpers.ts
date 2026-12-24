/** A recording of values that take no argument. */
export const constant = (value: unknown) => ({ call: () => value, inputs: [[]] });

/** One case for each value, for a function of one argument. */
export const each = <Value>(values: readonly Value[]): [Value][] => values.map((value) => [value]);

/** Every pair of the two lists. */
export const pairs = <Left, Right>(left: readonly Left[], right: readonly Right[]): [Left, Right][] =>
  left.flatMap((first) => right.map((second): [Left, Right] => [first, second]));

/** Numbers that come from a fixed seed, so a second run gives the same ones. */
export function seeded(seed: number): (count: number) => number {
  let state = seed;
  return (count) => {
    state = (state * 48271) % 2147483647;
    return state % count;
  };
}
