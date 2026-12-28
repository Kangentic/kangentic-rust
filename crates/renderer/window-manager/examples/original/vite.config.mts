/**
 * Serves the original's windows with the stand-ins of the recordings. `scripts/port-walk-serve.mjs` has none, and the
 * parts of a task window that other crates own are plain on both sides.
 * `npx vite --config crates/renderer/window-manager/examples/original/vite.config.mts # --kangentic-no-activity-hold`
 */
import { existsSync } from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
import { defineConfig, mergeConfig, type Plugin } from 'vite';

const root = process.cwd();
const crate = path.join(root, 'crates', 'renderer', 'window-manager');
const { worktreeViteConfig } = createRequire(import.meta.url)(path.join(root, 'scripts/worktree-vite-config.js'));
const same = (file: string) => path.resolve(file).toLowerCase();

/** The recorder draws in a page of its own making. These do it in the browser's. */
const inPage = new Map([
  [same(path.join(root, 'crates/renderer/hooks/fixtures/record/page.ts')), path.join(crate, 'examples/original/page.ts')],
  [same(path.join(root, 'crates/renderer/components/dialogs/task-detail/window/fixtures/record/draw.tsx')), path.join(root, 'crates/renderer/components/dialogs/task-detail/window/examples/original/draw.tsx')],
]);
/** Nothing has a size in the recorder. Here a popover has a place, and the real one finds it. */
const measures = same(path.join(root, 'src/renderer/hooks/usePopoverPosition.ts'));

function standIns(): Plugin {
  return {
    name: 'stand-ins',
    enforce: 'pre',
    async resolveId(source, importer, options) {
      if (!importer || !source.startsWith('.')) return null;
      const found = await this.resolve(source, importer, { ...options, skipSelf: true });
      if (!found) return null;
      const file = found.id.split('?')[0];
      const own = inPage.get(same(file));
      if (own) return own.replaceAll('\\', '/');
      if (same(file) === measures) return found;
      const standIn = path.join(crate, 'fixtures/stand-ins', path.relative(path.join(root, 'src'), file));
      return path.resolve(file).startsWith(path.join(root, 'src')) && existsSync(standIn) ? standIn.replaceAll('\\', '/') : found;
    },
  };
}

export default defineConfig(async () => mergeConfig(await worktreeViteConfig(root, 5251), {
  cacheDir: path.join(root, '.kangentic', 'vite-cache-windows'),
  plugins: [standIns()],
}));
