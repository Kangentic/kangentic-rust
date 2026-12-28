/** Where the stand-ins of other crates' parts write down what they are told. A scene sets it. */
export const outside: { note: (...line: unknown[]) => void } = { note: () => undefined };
