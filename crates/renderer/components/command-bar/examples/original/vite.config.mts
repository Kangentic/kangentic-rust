/**
 * Serves the original with the stand-ins of the recordings, and loads it again after an edit. TypeScript, because Vite
 * reads it.
 * `npx vite --config crates/renderer/components/command-bar/examples/original/vite.config.mts --port <free port>`
 */
import { existsSync } from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
import { defineConfig, mergeConfig, type Plugin, type UserConfig } from 'vite';

const root = process.cwd();
const source = path.join(root, 'src');
const crate = path.join(root, 'crates', 'renderer', 'components', 'command-bar');
const { worktreeViteConfig } = createRequire(import.meta.url)('../../../../../../scripts/worktree-vite-config.js') as {
  worktreeViteConfig: (projectDir: string, port: number) => Promise<UserConfig>;
};

function standIns(): Plugin {
  return {
    name: 'stand-ins',
    enforce: 'pre',
    async resolveId(name, importer, options) {
      if (!importer || !name.startsWith('.')) return null;
      const found = await this.resolve(name, importer, { ...options, skipSelf: true });
      if (!found) return null;
      const file = path.resolve(found.id.split('?')[0]);
      const standIn = path.join(crate, 'fixtures', 'stand-ins', path.relative(source, file));
      return file.startsWith(source) && existsSync(standIn) ? standIn.replaceAll('\\', '/') : found;
    },
  };
}

export default defineConfig(async () => mergeConfig(await worktreeViteConfig(root, 5262), {
  cacheDir: path.join(root, '.kangentic', 'vite-cache-command-terminal'),
  plugins: [standIns()],
}));
