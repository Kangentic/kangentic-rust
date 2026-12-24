// What `install.ts` does to the rest of the developer tools. `kangentic-devtools` has recordings of those parts, so
// here each only notes that it was used.
interface World { devtoolsCalls: unknown[]; devtoolsRunning: Set<string>; devtoolsPort: number | null }
export const world = globalThis as unknown as World;
export const note = (...call: unknown[]): void => { world.devtoolsCalls.push(call); };
