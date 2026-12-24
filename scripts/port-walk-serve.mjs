// Serves the page of the original that `scripts/port-walk.ts` plays on, and loads it again after an edit.
//   node scripts/port-walk-serve.mjs <port> # --kangentic-no-activity-hold
// Not `npx vite`: its settings leave everything under `.kangentic` unwatched, and a task's worktree is in there. So
// it goes on serving a file as it was before an edit.
import { createRequire } from 'node:module';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createServer } from 'vite';

const { worktreeViteConfig } = createRequire(import.meta.url)('./worktree-vite-config.js');

const port = Number(process.argv[2]);
if (!Number.isInteger(port) || port <= 0) {
  console.error('node scripts/port-walk-serve.mjs <port>');
  process.exit(2);
}
const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const server = await createServer(await worktreeViteConfig(root, port));
// It misses an edit made before its first look at the files is over, so it says nothing until then.
const watches = new Promise((done) => {
  server.watcher.once('ready', done);
  setTimeout(done, 60_000);
});
await server.listen();
await watches;
console.log(`serving ${root} at http://localhost:${port}/crates/<crate>/examples/original/index.html`);
