/** A recording of values that take no argument. */
export const constant = (value: unknown) => ({ call: () => value, inputs: [[]] });

/** One case for each value, for a function of one argument. */
export const each = <Value>(values: readonly Value[]): [Value][] => values.map((value) => [value]);

/** Every pair of the two lists. */
export const pairs = <Left, Right>(left: readonly Left[], right: readonly Right[]): [Left, Right][] =>
  left.flatMap((first) => right.map((second): [Left, Right] => [first, second]));
