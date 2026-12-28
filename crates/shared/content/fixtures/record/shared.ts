/** A constant, recorded whole. */
export const constant = (value: unknown) => ({ call: () => value, inputs: [[]] });

/** One case for each value, as the only argument. */
export const each = (values: unknown[]) => values.map((value) => [value]);

/** Typed values that Rust reads and writes again. */
export const samples = <Type>(values: Type[]) => ({ call: (value: Type) => value, inputs: each(values) });
