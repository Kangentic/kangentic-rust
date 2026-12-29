// Colors real files of this repo with monaco's own tokenizers, for the port to be held against.
//
//   node scripts/port-trials/token-files.mjs <out.json> [files of each kind]
//   cargo run --release -p kangentic-diff-editor --example colors -- <out.json>
//
// The second command prints each line that comes out different.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import esbuild from 'esbuild';

const [out, count = '60'] = process.argv.slice(2);
const languages = {
  ts: 'typescript', tsx: 'typescript', js: 'javascript', mjs: 'javascript', rs: 'rust', md: 'markdown', json: 'json', css: 'css',
  yml: 'yaml', html: 'html', svg: 'xml', sh: 'shell', ps1: 'powershell', py: 'python', po: 'plaintext', toml: 'plaintext',
};

const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'token-files-'));
const bundle = path.join(folder, 'monaco.mjs');
await esbuild.build({
  entryPoints: ['crates/libraries/diff-editor/fixtures/tokens.ts'],
  bundle: true, format: 'esm', platform: 'node', outfile: bundle, logLevel: 'error', loader: { '.css': 'empty', '.ttf': 'empty' },
});
const { tokensOf } = await import(pathToFileURL(bundle).href);

const files = execFileSync('git', ['ls-files'], { encoding: 'utf8', maxBuffer: 1 << 28 }).split('\n').filter(Boolean);
const cases = [];
let lineCount = 0;
let spent = 0;
await tokensOf('json', ['{}']);
for (const [extension, language] of Object.entries(languages)) {
  if (language === 'plaintext') continue;
  const own = files.filter((file) => file.endsWith(`.${extension}`));
  const step = Math.max(1, Math.floor(own.length / Number(count)));
  for (let index = 0; index < own.length; index += step) {
    const text = fs.readFileSync(own[index], 'utf8');
    if (text.length > 400_000 || !text.isWellFormed()) continue;
    const started = performance.now();
    const lines = await tokensOf(language, text.split(/\r\n|\r|\n/));
    spent += performance.now() - started;
    lineCount += lines.length;
    cases.push({ file: own[index], language, lines });
  }
}
fs.writeFileSync(out, JSON.stringify(cases));
fs.rmSync(folder, { recursive: true, force: true });
console.log(`${cases.length} files, ${lineCount} lines. monaco took ${Math.round(spent)} ms`);
process.exit(0);
