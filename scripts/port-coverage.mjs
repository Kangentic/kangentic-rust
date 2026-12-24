// Adds up which originals the crates say they cover, so nothing is forgotten or ported twice.
//
//   node scripts/port-coverage.mjs                    totals per folder
//   node scripts/port-coverage.mjs --left src/main/git   the files under a folder no crate covers
//   node scripts/port-coverage.mjs --check            fail on a wrong path or a file claimed twice
//   node scripts/port-coverage.mjs --open             what crates still take from a task that had not landed
//
// A crate declares its originals in its own Cargo.toml, so no two tasks edit the same list:
//
//   [package.metadata.port]
//   sources = ["src/main/git/git-quoted-path.ts"]
//   partial = [{ path = "src/main/git/base-ref.ts", left = "resolveBaseRef starts git" }]
//   open = [{ name = "removeWorktree", from = "src/main/git/worktree-manager.ts" }]
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const originals = new Set(execFileSync('git', ['-C', root, 'ls-files', '-z', '--', 'src', 'packages'], { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 })
  .split('\0').filter((file) => /\.(ts|tsx|js|mjs|cjs)$/.test(file) && !file.endsWith('.d.ts')));
const metadata = JSON.parse(execFileSync('cargo', ['metadata', '--no-deps', '--format-version', '1', '--offline'], { cwd: root, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 }));

const done = new Map();
const partial = new Map();
const open = [];
const problems = [];
for (const { name, metadata: packageMetadata } of metadata.packages) {
  const port = packageMetadata?.port;
  if (!port) continue;
  for (const key of Object.keys(port)) if (!['sources', 'partial', 'open'].includes(key)) problems.push(`${name}: unknown key "${key}" under [package.metadata.port]`);
  for (const source of port.sources ?? []) {
    if (!originals.has(source)) problems.push(`${name}: ${source} is not an original`);
    else if (done.has(source)) problems.push(`${source} is claimed by both ${done.get(source)} and ${name}`);
    else done.set(source, name);
  }
  for (const entry of port.open ?? []) {
    if (!entry.name || !originals.has(entry.from)) problems.push(`${name}: an open entry needs a name and the original it comes from (${entry.name ?? 'no name'}, ${entry.from ?? 'no file'})`);
    else open.push({ ...entry, crate: name });
  }
  for (const entry of port.partial ?? []) {
    if (!originals.has(entry.path)) problems.push(`${name}: ${entry.path} is not an original`);
    else if (!entry.left) problems.push(`${name}: say what is left of ${entry.path}`);
    else partial.set(entry.path, [...(partial.get(entry.path) ?? []), `${name}: ${entry.left}`]);
  }
}
for (const source of partial.keys()) if (done.has(source)) problems.push(`${source} is both finished in ${done.get(source)} and partial in ${partial.get(source).join(', ')}`);

const leftIndex = process.argv.indexOf('--left');
if (process.argv.includes('--open')) {
  for (const { crate, name, from } of open) console.log(`${crate} needs ${name} from ${from}${done.has(from) ? `, now in ${done.get(from)}` : ', not on main yet'}`);
  console.log(`${open.length} open`);
} else if (leftIndex !== -1) {
  const folder = (process.argv[leftIndex + 1] ?? 'src').replaceAll('\\', '/').replace(/\/$/, '');
  for (const file of originals) {
    if (done.has(file) || !(file === folder || file.startsWith(`${folder}/`))) continue;
    console.log(partial.has(file) ? `${file}  (partial, ${partial.get(file).join('; ')})` : file);
  }
} else {
  const areas = new Map();
  for (const file of originals) {
    const area = file.split('/').slice(0, 3).join('/').replace(/\/[^/]*\.[^/]*$/, '');
    const row = areas.get(area) ?? { files: 0, lines: 0, doneLines: 0, partialFiles: 0 };
    const lines = fs.readFileSync(path.join(root, file), 'utf8').split('\n').length;
    row.files += 1;
    row.lines += lines;
    if (done.has(file)) row.doneLines += lines;
    if (partial.has(file)) row.partialFiles += 1;
    areas.set(area, row);
  }
  const sum = (key) => [...areas.values()].reduce((total, row) => total + row[key], 0);
  if (!process.argv.includes('--check')) {
    for (const [area, row] of [...areas].sort(([, left], [, right]) => right.lines - left.lines)) {
      const note = row.partialFiles > 0 ? `  ${row.partialFiles} partial` : '';
      console.log(`${`${Math.floor(row.doneLines / row.lines * 100)}%`.padStart(4)}  ${String(row.lines).padStart(7)} lines  ${area}${note}`);
    }
  }
  console.log(`covered ${sum('doneLines')} of ${sum('lines')} lines (${(sum('doneLines') / sum('lines') * 100).toFixed(2)}%), ${done.size} of ${originals.size} files, ${partial.size} partial`);
}
if (problems.length > 0) {
  console.error(problems.map((problem) => `port-coverage: ${problem}`).join('\n'));
  process.exit(1);
}
