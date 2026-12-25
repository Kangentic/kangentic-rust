// Parts of Electron and electron-updater that a recording gives the original.

/** Puts these in the place of the module's own. Each file of the bundle has an object of its own for the module, and
 *  the recorder's stand-in refuses what is on it. */
function provide(variable: string, holder: string, parts: Record<string, unknown>): void {
  (globalThis as Record<string, unknown>)[holder] = parts;
  for (let number = 1; number < 400; number += 1) {
    const name = `${variable}${number === 1 ? '' : number}`;
    eval(`if (typeof ${name} !== 'undefined') for (const part of Object.keys(globalThis.${holder})) Object.defineProperty(${name}, part, { value: globalThis.${holder}[part], configurable: true })`);
  }
}

/** Puts these in the place of the original's functions of the same names, and returns what puts those back. The bundle
 *  numbers a name that several files have, and each of them is replaced. */
export function replaceFunctions(functions: Record<string, unknown>): () => void {
  const holder = globalThis as Record<string, unknown>;
  const real: Record<string, unknown> = {};
  const put = (parts: Record<string, unknown>): void => {
    holder.portFunctions = parts;
    for (const name of Object.keys(parts)) eval(`${name} = globalThis.portFunctions[${JSON.stringify(name)}]`);
  };
  const parts: Record<string, unknown> = {};
  for (const [name, part] of Object.entries(functions)) {
    for (let number = 1; number < 20; number += 1) {
      const numbered = `${name}${number === 1 ? '' : number}`;
      const found: unknown = eval(`typeof ${numbered} === 'undefined' ? undefined : ${numbered}`);
      if (found === undefined) continue;
      real[numbered] = found;
      parts[numbered] = part;
    }
  }
  put(parts);
  return () => put(real);
}

/** Keeps what `setImmediate` is given until `run`. Node's mocked one runs a timer again and again when that timer sets one. */
export function holdImmediates(): { run: () => void; restore: () => void } {
  const real = globalThis.setImmediate;
  const waiting: Array<() => void> = [];
  globalThis.setImmediate = ((work: () => void) => { waiting.push(work); }) as never;
  return {
    run: () => { while (waiting.length > 0) waiting.shift()?.(); },
    restore: () => { globalThis.setImmediate = real; },
  };
}

export const provideElectron = (parts: Record<string, unknown>): void => provide('import_electron', 'portElectron', parts);
export const provideElectronUpdater = (parts: Record<string, unknown>): void => provide('import_electron_updater', 'portElectronUpdater', parts);
