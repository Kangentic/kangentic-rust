/**
 * Serves the original with the stand-ins of the recordings, and the recorder's scenes in a real page.
 * `npx vite --config crates/renderer/components/dialogs/task-detail/window/examples/original/vite.config.mts`
 */
import { existsSync } from 'node:fs';
import path from 'node:path';
import { defineConfig, mergeConfig, type Plugin, type UserConfigFnObject } from 'vite';
import base from '../../../../../../../../vite.config.mts';

const root = process.cwd();
const crate = path.join(root, 'crates', 'renderer', 'components', 'dialogs', 'task-detail', 'window');
const same = (file: string) => path.resolve(file).toLowerCase();

/** The recorder draws in a page of its own making. These two do it in the browser's. */
const inPage = new Map([
  [same(path.join(root, 'crates/renderer/hooks/fixtures/record/page.ts')), path.join(crate, 'examples/original/page.ts')],
  [same(path.join(crate, 'fixtures/record/draw.tsx')), path.join(crate, 'examples/original/draw.tsx')],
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

export default defineConfig((environment) => mergeConfig((base as UserConfigFnObject)(environment), {
  root,
  cacheDir: path.join(root, '.kangentic', 'vite-cache-task-detail'),
  plugins: [standIns()],
  // `compare.ts` is asked for by this address, and other crates serve their originals at 5199.
  server: { port: 5248, strictPort: true },
}));
