// Records what the components of the originals draw first, and what the functions beside them answer. Run it from
// the repository's root:
//
//   node crates/ui-backlog/fixtures/record-markup.mts           writes the recordings
//   node crates/ui-backlog/fixtures/record-markup.mts --check   fails when one is out of date
//
// scripts/port-record.mjs has no compiler for the texts of a component, so these are compiled here. Every call to
// the main process fails, which a first drawing never makes.
import fs from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';
import babel from '@babel/core';
import esbuild from 'esbuild';

const fixtures = import.meta.dirname;
const root = path.resolve(fixtures, '../../..');

const bundle = await esbuild.build({
  entryPoints: [path.join(fixtures, 'record/markup.ts')],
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
    name: 'texts',
    setup(builder) {
      // A drawing to text wants the value a server has. Here it is the one a store holds.
      builder.onLoad({ filter: /[\\/]react[\\/]cjs[\\/]react\.production\.js$/ }, ({ path: file }) => ({
        contents: `${fs.readFileSync(file, 'utf8')}\nconst whole = exports.useSyncExternalStore;\nexports.useSyncExternalStore = (subscribe, read, onServer) => whole(subscribe, read, onServer ?? read);\n`,
        loader: 'js',
      }));
      builder.onLoad({ filter: /[\\/]src[\\/].*\.tsx?$/ }, ({ path: file }) => {
        const text = fs.readFileSync(file, 'utf8');
        if (!/@lingui\/(react|core)\/macro/.test(text)) return undefined;
        const contents = babel.transformSync(text, {
          filename: file,
          configFile: false,
          babelrc: false,
          parserOpts: { plugins: ['typescript', 'jsx'] },
          plugins: ['@lingui/babel-plugin-lingui-macro'],
        })?.code ?? '';
        return { contents, loader: path.extname(file).slice(1) as 'ts' | 'tsx', resolveDir: path.dirname(file) };
      });
    },
  }],
});
const sources = Object.keys(bundle.metafile.inputs).map((file) => file.replaceAll('\\', '/')).filter((file) => file.startsWith('src/')).sort();

type Recordings = Record<string, { input: unknown[]; output: unknown }[]>;
const module = { exports: {} as { default: Recordings } };
new Function('require', 'module', 'exports', bundle.outputFiles[0].text)(createRequire(import.meta.url), module, module.exports);

for (const [name, cases] of Object.entries(module.exports.default)) {
  const lines = cases.map((one) => `    ${JSON.stringify(one)}`).join(',\n');
  const recording = `{\n  "sources": ${JSON.stringify(sources)},\n  "cases": [\n${lines}\n  ]\n}\n`;
  const file = path.join(fixtures, `${name}.json`);
  if (!process.argv.includes('--check')) fs.writeFileSync(file, recording);
  else if (fs.readFileSync(file, 'utf8').replaceAll('\r\n', '\n') !== recording) throw new Error(`${name} is out of date`);
  console.log(`${name}: ${cases.length} cases`);
}
