/** What the runs found, one file of lines for each program, and which build each file was played against. */
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';

/** What the rig puts around the port's page. The original's page brings its own mock, and the rig adds nothing. */
const PLAYED_WITH = ['playwright-shim.ts', 'serve.mjs', 'page-core.mjs', 'shapes.mjs', 'table.mjs'];

/** Says whether two runs played the same thing: the built page, and what the rig puts around it. */
export function buildKey(root, folder, isOriginal) {
  const hash = createHash('sha256');
  const files = fs.readdirSync(folder, { withFileTypes: true, recursive: true })
    .filter((one) => one.isFile())
    .map((one) => path.join(one.parentPath, one.name))
    .sort();
  for (const name of isOriginal ? [] : PLAYED_WITH) files.push(path.join(root, 'scripts', 'port-spec', name));
  for (const file of files) hash.update(path.basename(file)).update(fs.readFileSync(file));
  return hash.digest('hex').slice(0, 16);
}

export function openResults(output) {
  const casesFile = path.join(output, 'cases.jsonl');
  const buildsFile = path.join(output, 'builds.json');
  let files = new Map();

  function reload() {
    files = new Map();
    if (!fs.existsSync(casesFile)) return;
    for (const line of fs.readFileSync(casesFile, 'utf8').split('\n')) {
      if (line === '') continue;
      const { spec, cases } = JSON.parse(line);
      // A file that was played again has a later line.
      files.set(spec, cases);
    }
  }

  function write() {
    const lines = [...files].map(([spec, cases]) => `${JSON.stringify({ spec, cases })}\n`);
    fs.mkdirSync(output, { recursive: true });
    fs.writeFileSync(casesFile, lines.join(''));
  }

  reload();
  return {
    reload,
    has: (spec) => files.has(spec),
    casesOf: (spec) => files.get(spec) ?? null,
    /** Forgets what another build of this tier gave. */
    useBuild(tier, key) {
      const builds = fs.existsSync(buildsFile) ? JSON.parse(fs.readFileSync(buildsFile, 'utf8')) : {};
      if (builds[tier] === key) return;
      for (const spec of [...files.keys()]) if (spec.startsWith(`${tier}/`)) files.delete(spec);
      write();
      if (tier === 'ui') fs.rmSync(path.join(output, 'drawn.txt'), { force: true });
      fs.writeFileSync(buildsFile, `${JSON.stringify({ ...builds, [tier]: key })}\n`);
    },
  };
}

/** The names of the cases of some files, without playing one. */
export function listCases(root, specs) {
  const names = new Map(specs.map((spec) => [spec, []]));
  if (specs.length === 0) return names;
  const output = path.join(root, 'dist', 'port-spec', 'listed');
  fs.mkdirSync(output, { recursive: true });
  const list = path.join(output, `files-${process.pid}.json`);
  fs.writeFileSync(list, JSON.stringify(specs));
  const { status, stdout, stderr } = spawnSync(process.execPath, [
    path.join(root, 'node_modules', 'playwright', 'cli.js'), 'test', '--list',
    '--config', path.join(root, 'scripts', 'port-spec', 'playwright.config.ts'),
  ], {
    cwd: root,
    encoding: 'utf8',
    maxBuffer: 64 * 1024 * 1024,
    windowsHide: true,
    env: { ...process.env, PORT_SPEC_FILES: list, PORT_SPEC_OUTPUT: output, PORT_SPEC_WORKERS: '1', PORT_SPEC_LIST: '1' },
  });
  fs.rmSync(list, { force: true });
  if (status !== 0) throw new Error(`Playwright cannot read the files:\n${stdout}${stderr}`);
  for (const line of stdout.split('\n')) {
    if (!line.startsWith('{"spec"')) continue;
    const { spec, name } = JSON.parse(line);
    names.get(spec)?.push(name);
  }
  return names;
}
