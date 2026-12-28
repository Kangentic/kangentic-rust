// `original-fs` is Electron's. Under plain Node it does not load, and `src/main/git/original-fs.ts` then uses
// `node:fs`, which the recorder keeps in memory. The recorder's stand-in for it would load, so between this file
// and `without-original-fs-ends.ts` making a stand-in fails. `node:fs` is loaded here first, so it has its own.
import 'node:fs';

const state = globalThis as unknown as { Proxy: ProxyConstructor; realProxy?: ProxyConstructor };
state.realProxy = state.Proxy;
state.Proxy = class { constructor() { throw new Error('there is no original-fs under plain Node'); } } as unknown as ProxyConstructor;
