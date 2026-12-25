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

/** Puts these in the place of the original's functions of the same names, and returns what puts those back. */
export function replaceFunctions(functions: Record<string, unknown>): () => void {
  const holder = globalThis as Record<string, unknown>;
  const real: Record<string, unknown> = {};
  const put = (parts: Record<string, unknown>): void => {
    holder.portFunctions = parts;
    for (const name of Object.keys(parts)) eval(`${name} = globalThis.portFunctions[${JSON.stringify(name)}]`);
  };
  for (const name of Object.keys(functions)) real[name] = eval(name);
  put(functions);
  return () => put(real);
}

export const provideElectron = (parts: Record<string, unknown>): void => provide('import_electron', 'portElectron', parts);
export const provideElectronUpdater = (parts: Record<string, unknown>): void => provide('import_electron_updater', 'portElectronUpdater', parts);
