// Parts of Electron that a recording gives the original.

/** Puts these in the place of Electron's own. Each file of the bundle has an object of its own for the module, and the
 *  recorder's stand-in refuses what is on it. */
export function provideElectron(parts: Record<string, unknown>): void {
  (globalThis as Record<string, unknown>).portElectron = parts;
  for (let number = 1; number < 400; number += 1) {
    const name = `import_electron${number === 1 ? '' : number}`;
    eval(`if (typeof ${name} !== 'undefined') for (const part of Object.keys(globalThis.portElectron)) Object.defineProperty(${name}, part, { value: globalThis.portElectron[part], configurable: true })`);
  }
}
