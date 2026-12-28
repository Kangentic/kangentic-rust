/**
 * The original's Vite dev server, for the few specs that test that server or ask it for a source file. Only a run
 * with `--original` needs it.
 */
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

/** The specs that load from `DEV_SERVER_URL` of `tests/app/screens/dev-server.ts`. */
export const VITE_SPECS = new Set([
  'ui/changes-panel-lazy-retry.spec.ts',
  'ui/dev-restart.spec.ts',
  'ui/goto-vite-boot-retry.spec.ts',
  'ui/stats-lazy-retry.spec.ts',
  'ui/task-changes-dialog-lazy-retry.spec.ts',
]);

export async function startViteServer(root) {
  const { createServer } = await import(pathToFileURL(path.join(root, 'node_modules', 'vite', 'dist', 'node', 'index.js')).href);
  // `node_modules` of a worktree is a link into the main checkout, whose own cache the running app uses.
  const cacheDir = path.join(root, 'dist', 'port-spec', 'vite-cache');
  fs.mkdirSync(cacheDir, { recursive: true });
  const server = await createServer({
    root,
    configFile: path.join(root, 'vite.config.mts'),
    cacheDir,
    logLevel: 'error',
    server: { host: 'localhost', port: 0, strictPort: false, open: false },
  });
  await server.listen();
  const address = server.httpServer.address();
  return { port: address.port, close: () => server.close() };
}
