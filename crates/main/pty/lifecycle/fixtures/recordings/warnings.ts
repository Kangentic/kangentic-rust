/** Runs `body` with what it logs in `lines`. */
export async function withWarnings<T>(lines: string[], body: () => Promise<T>): Promise<T> {
  const real = { warn: console.warn, log: console.log };
  console.warn = (...parts: unknown[]) => { lines.push(parts.map(String).join(' ')); };
  console.log = console.warn;
  try {
    return await body();
  } finally {
    Object.assign(console, real);
  }
}
