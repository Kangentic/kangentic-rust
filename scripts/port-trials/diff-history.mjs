// Compares real file changes of this repo's history with monaco's own line comparisons, for the port to be held against.
//
//   node scripts/port-trials/diff-history.mjs <out.json> [count]
//   cargo run --release -p kangentic-diff-editor --example history -- <out.json>
//
// The second command prints each change that comes out different.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import esbuild from 'esbuild';

const [out, count = '500'] = process.argv.slice(2);
const git = (...args) => execFileSync('git', args, { encoding: 'utf8', maxBuffer: 1 << 28 });

const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'diff-history-'));
const bundle = path.join(folder, 'monaco.mjs');
await esbuild.build({
  stdin: {
    contents: `export { DefaultLinesDiffComputer } from './node_modules/monaco-editor/esm/vs/editor/common/diff/defaultLinesDiffComputer/defaultLinesDiffComputer.js';
      export { LegacyLinesDiffComputer } from './node_modules/monaco-editor/esm/vs/editor/common/diff/legacyLinesDiffComputer.js';`,
    resolveDir: process.cwd(),
  },
  bundle: true, format: 'esm', platform: 'node', outfile: bundle, logLevel: 'error',
});
const { DefaultLinesDiffComputer, LegacyLinesDiffComputer } = await import(pathToFileURL(bundle).href);
fs.rmSync(folder, { recursive: true, force: true });

const changed = git('log', '--no-merges', '--diff-filter=M', '--raw', '--no-abbrev', '--format=', '-n', '4000', '--', '*.ts', '*.tsx', '*.md', '*.json', '*.css', '*.js', '*.yml')
  .split('\n').filter(Boolean).map((line) => line.split(/\s+/)).map(([, , before, after, , file]) => ({ before, after, file }));
// Spread over the whole history.
const step = Math.max(1, Math.floor(changed.length / Number(count)));
const cases = [];
const numbers = (range) => [range.startLineNumber, range.startColumn, range.endLineNumber, range.endColumn];
const spent = { advanced: 0, legacy: 0 };
for (let index = 0; index < changed.length && cases.length < Number(count) * 4; index += step) {
  const { before, after, file } = changed[index];
  const texts = [before, after].map((blob) => git('cat-file', 'blob', blob));
  if (texts.some((text) => text.length > 400_000 || !text.isWellFormed())) continue;
  const [original, modified] = texts.map((text) => text.split(/\r\n|\r|\n/));
  for (const algorithm of ['advanced', 'legacy']) {
    for (const ignoreTrimWhitespace of [false, true]) {
      const computer = algorithm === 'advanced' ? new DefaultLinesDiffComputer() : new LegacyLinesDiffComputer();
      const started = performance.now();
      const { changes } = computer.computeDiff(original, modified, { ignoreTrimWhitespace, maxComputationTimeMs: 0, computeMoves: false });
      spent[algorithm] += performance.now() - started;
      cases.push({
        file, algorithm, ignoreTrimWhitespace, original: texts[0], modified: texts[1],
        changes: changes.map((change) => [
          change.original.startLineNumber, change.original.endLineNumberExclusive, change.modified.startLineNumber, change.modified.endLineNumberExclusive,
          change.innerChanges?.map((inner) => [...numbers(inner.originalRange), ...numbers(inner.modifiedRange)]) ?? null,
        ]),
      });
    }
  }
}
fs.writeFileSync(out, JSON.stringify(cases));
console.log(`${cases.length / 4} file changes. monaco took ${Math.round(spent.advanced)} ms for advanced, ${Math.round(spent.legacy)} ms for legacy`);
