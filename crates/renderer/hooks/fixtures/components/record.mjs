// Records an original that imports the app's components, which scripts/port-record.mjs cannot bundle.
//
//   node crates/renderer/hooks/fixtures/components/record.mjs           write the recordings
//   node crates/renderer/hooks/fixtures/components/record.mjs --check   fail when they are out of date
//
// It is that script with one more step, so every guard of it holds. The step does what the app's own bundler
// does for a file taken as text, and puts stand-ins for workers and for the text macros of components. So a scene
// that draws a component or starts a worker throws.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { createRequire } from 'node:module';
import { fileURLToPath, pathToFileURL } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, '../../../../..');
const recorder = path.join(root, 'scripts/port-record.mjs');
const { resolve } = createRequire(recorder);
const address = (file) => JSON.stringify(pathToFileURL(file).href);

const STAND_INS = `setup(builder) {
      builder.onResolve({ filter: /^@lingui\\/(core|react)\\/macro$/ }, ({ path: name }) => ({ path: name, namespace: 'app-bundler' }));
      builder.onResolve({ filter: /\\?(worker|url)$/ }, ({ path: name }) => ({ path: name, namespace: 'app-bundler' }));
      builder.onResolve({ filter: /\\?raw$/ }, async ({ path: name, ...from }) => ({ path: (await builder.resolve(name.slice(0, -4), from)).path, namespace: 'app-text' }));
      builder.onLoad({ filter: /.*/, namespace: 'app-text' }, ({ path: file }) => ({ contents: fs.readFileSync(file, 'utf8'), loader: 'text' }));
      builder.onLoad({ filter: /.*/, namespace: 'app-bundler' }, ({ path: name }) => ({
        contents: 'const refuse = () => { throw new Error(' + JSON.stringify(name + ' is a stand-in') + '); };'
          + (name.includes('?') ? 'export default refuse;' : 'const message = () => ({ id: "stand-in" }); export { message as msg, message as defineMessage, ' + ['Trans', 'Plural', 'Select', 'SelectOrdinal', 'useLingui', 't', 'plural', 'select', 'selectOrdinal'].map((made) => 'refuse as ' + made).join(', ') + ' };'),
      }));`;

let text = fs.readFileSync(recorder, 'utf8');
for (const [from, to] of [
  ['setup(builder) {', STAND_INS],
  ["from 'esbuild'", `from ${address(resolve('esbuild'))}`],
  ["from './port-originals.mjs'", `from ${address(path.join(root, 'scripts/port-originals.mjs'))}`],
  // The macros stay as they are, so that the stand-ins above take their place.
  ['originalContents(file)', 'originalContents(file, true)'],
  ["from './port-record-standins.mjs'", `from ${address(path.join(root, 'scripts/port-record-standins.mjs'))}`],
  ["path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..')", JSON.stringify(root)],
]) {
  if (text.split(from).length !== 2) throw new Error(`scripts/port-record.mjs changed: it has to hold ${from} once`);
  text = text.replace(from, () => to);
}

const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'port-record-components-'));
process.on('exit', () => fs.rmSync(folder, { recursive: true, force: true }));
const extended = path.join(folder, 'port-record.mjs');
fs.writeFileSync(extended, text);
process.argv.splice(2, 0, path.join(here, 'record.ts'));
await import(pathToFileURL(extended).href);
