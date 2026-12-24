// Records what the components of a task's window draw. Run it from the repository's root:
//
//   node crates/ui-task-detail/fixtures/components/record.mts           writes the recordings
//   node crates/ui-task-detail/fixtures/components/record.mts --check   fails when one is out of date
//
// scripts/port-record.mjs runs functions. The texts of these need Lingui's compiler, and they draw what other
// crates own. So they run here, on React itself, with stand-ins for those parts.
import fs from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';
import babel from '@babel/core';
import esbuild from 'esbuild';

const here = import.meta.dirname;
const root = path.resolve(here, '../../../..');

/** What `parts.tsx` stands in for, below `src/renderer/`. */
const PARTS = ['hooks/useBranchSettings'];
const parts = path.join(here, 'parts.tsx');

const bundle = await esbuild.build({
  entryPoints: [path.join(here, 'scenes.tsx')],
  absWorkingDir: root,
  tsconfig: path.join(root, 'tsconfig.json'),
  bundle: true,
  write: false,
  platform: 'node',
  format: 'cjs',
  jsx: 'automatic',
  metafile: true,
  logLevel: 'error',
  define: { __KANGENTIC_DEV__: 'false', 'import.meta.env': '{}', 'process.env.NODE_ENV': '"production"' },
  loader: { '.css': 'empty', '.wav': 'empty', '.svg': 'empty', '.png': 'empty' },
  plugins: [{
    name: 'originals',
    setup(builder) {
      builder.onLoad({ filter: /[\\/]src[\\/].*\.tsx?$/ }, ({ path: file }) => {
        const name = path.relative(path.join(root, 'src/renderer'), file).replaceAll('\\', '/').replace(/\.tsx?$/, '');
        if (PARTS.includes(name)) return { contents: `export * from ${JSON.stringify(parts)};`, resolveDir: root };
        const text = fs.readFileSync(file, 'utf8');
        if (!/@lingui\/(react|core)\/macro/.test(text)) return undefined;
        const compiled = babel.transformSync(text, {
          filename: file,
          configFile: false,
          babelrc: false,
          parserOpts: { plugins: ['typescript', 'jsx'] },
          plugins: ['@lingui/babel-plugin-lingui-macro'],
        });
        return { contents: compiled?.code ?? '', loader: path.extname(file).slice(1) as 'ts' | 'tsx', resolveDir: path.dirname(file) };
      });
    },
  }],
});
const sources = Object.keys(bundle.metafile.inputs)
  .map((file) => file.replaceAll('\\', '/'))
  .filter((file) => file.startsWith('src/') && !PARTS.some((part) => file.startsWith(`src/renderer/${part}.`)))
  .sort();

/** Values as port-record.mjs writes them, so the tests read both kinds of recording alike. */
function plain(value: unknown): unknown {
  if (value === undefined) return { $js: 'undefined' };
  if (Array.isArray(value)) return value.map(plain);
  if (value === null || typeof value !== 'object') return value;
  return Object.fromEntries(Object.entries(value).map(([key, member]) => [key, plain(member)]));
}

type Recordings = Record<string, { call: (...input: never[]) => unknown; inputs: unknown[][] }>;
const loaded = { exports: {} as { default: Recordings } };
new Function('require', 'module', 'exports', bundle.outputFiles[0].text)(createRequire(import.meta.url), loaded, loaded.exports);
for (const [name, { call, inputs }] of Object.entries(loaded.exports.default)) {
  const lines: string[] = [];
  for (const input of inputs) lines.push(`    ${JSON.stringify(plain({ input, output: await call(...(input as never[])) }))}`);
  const recording = `{\n  "sources": ${JSON.stringify(sources)},\n  "cases": [\n${lines.join(',\n')}\n  ]\n}\n`;
  const file = path.join(here, `${name}.json`);
  if (!process.argv.includes('--check')) fs.writeFileSync(file, recording);
  else if (fs.readFileSync(file, 'utf8').replaceAll('\r\n', '\n') !== recording) throw new Error(`${name} is out of date`);
  console.log(`${name}: ${inputs.length} cases`);
}
