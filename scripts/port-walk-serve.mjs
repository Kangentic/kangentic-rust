// Serves the page of the original that `scripts/port-walk.ts` plays on, and loads it again after an edit.
//   node scripts/port-walk-serve.mjs <port> [<crate>] # --kangentic-no-activity-hold
// With a crate, named by its folder below crates/, a file under its `fixtures/stand-ins/` takes the place of the original with the same path under `src/`,
// as in a recording. So a part that another crate has can be the same small thing in both pages.
// Not `npx vite`: its settings leave everything under `.kangentic` unwatched, and a task's worktree is in there. So
// it goes on serving a file as it was before an edit.
import { existsSync } from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createServer, normalizePath } from 'vite';

const { worktreeViteConfig } = createRequire(import.meta.url)('./worktree-vite-config.js');

const port = Number(process.argv[2]);
if (!Number.isInteger(port) || port <= 0) {
  console.error('node scripts/port-walk-serve.mjs <port> [<crate>]');
  process.exit(2);
}
const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
/** Gives a page the stand-ins of a crate. */
const standIns = (crate) => {
  const originals = `${normalizePath(path.join(root, 'src'))}/`;
  const replaced = `${normalizePath(path.join(root, 'crates', crate, 'fixtures', 'stand-ins'))}/`;
  return {
    name: 'port-walk-stand-ins',
    enforce: 'pre',
    async resolveId(source, importer, options) {
      const found = await this.resolve(source, importer, { ...options, skipSelf: true });
      if (!found?.id.startsWith(originals)) return found;
      const standIn = replaced + found.id.slice(originals.length);
      return existsSync(standIn) ? standIn : found;
    },
  };
};
const config = await worktreeViteConfig(root, port);
const crate = process.argv[3];
if (crate && !crate.startsWith('#')) config.plugins = [standIns(crate), ...(config.plugins ?? [])];
const server = await createServer(config);
// It misses an edit made before its first look at the files is over, so it says nothing until then.
const watches = new Promise((done) => {
  server.watcher.once('ready', done);
  setTimeout(done, 60_000);
});
await server.listen();
await watches;
console.log(`serving ${root} at http://localhost:${port}/crates/<crate>/examples/original/index.html`);
