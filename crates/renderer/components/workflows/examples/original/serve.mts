/**
 * Serves the page of the original as `scripts/port-walk-serve.mjs` does, with `stand-ins.tsx` in place of the parts that
 * other crates port. TypeScript, because Vite is configured in it.
 *   node crates/renderer/components/workflows/examples/original/serve.mts <port> # --kangentic-no-activity-hold
 */
import { createRequire } from 'node:module';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createServer, type Plugin } from 'vite';

const { worktreeViteConfig } = createRequire(import.meta.url)('../../../../../../scripts/worktree-vite-config.js');

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, '../../../../../..');
const port = Number(process.argv[2]);
if (!Number.isInteger(port) || port <= 0) {
  console.error('node crates/renderer/components/workflows/examples/original/serve.mts <port>');
  process.exit(2);
}

/** Which imports of which file get the stand-ins. Everything else that asks for them gets the real ones. */
const STAND_INS: Record<string, string[]> = {
  'WorkflowAgentPane.tsx': ['/useTerminal', '/useTerminalRefit', '/useTerminalFileDrop', '/terminal-arrival-focus', '/FileDropOverlay', '/TerminalFindBar'],
  'WorkflowsDetailLayer.tsx': ['/MonitorDetailLayer'],
};

const standIns: Plugin = {
  name: 'workflows-stand-ins',
  enforce: 'pre',
  resolveId(source, importer) {
    const wanted = importer && STAND_INS[path.basename(importer.split('?')[0])];
    return wanted?.some((name) => source.endsWith(name)) ? path.join(here, 'stand-ins.tsx').replaceAll('\\', '/') : null;
  },
};

const config = await worktreeViteConfig(root, port);
const server = await createServer({ ...config, cacheDir: path.join(root, '.kangentic', 'vite-cache-workflows'), plugins: [standIns, ...config.plugins] });
// It misses an edit made before its first look at the files is over, so it says nothing until then.
const watches = new Promise((done) => {
  server.watcher.once('ready', done);
  setTimeout(done, 60_000);
});
await server.listen();
await watches;
console.log(`serving http://localhost:${port}/crates/renderer/components/workflows/examples/original/index.html`);
