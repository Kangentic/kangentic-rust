/** What the runs found, one file of lines for each program, and which build each file was played against. */
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { fileOf, helpersOf, rustCases } from './files.mjs';
import { isRust, rustTextKey } from './rust-screens.mjs';

/** What the rig puts around both pages. */
const PLAYED_WITH = ['playwright-shim.ts', 'clock.ts', 'playwright.config.ts', 'serve.mjs'];
/** And around the port's alone. The original's page brings its own mock. */
const PORT_PLAYED_WITH = ['page-core.mjs', 'page-editor.mjs', 'page-fill.mjs', 'shapes.mjs', 'table.mjs'];

/** Says whether two runs played the same thing: the built page, what the rig puts around it, and what the specs load. */
export function buildKey(root, folder, isOriginal) {
  const hash = createHash('sha256');
  const files = fs.readdirSync(folder, { withFileTypes: true, recursive: true })
    .filter((one) => one.isFile())
    .map((one) => path.join(one.parentPath, one.name))
    .sort();
  for (const name of isOriginal ? PLAYED_WITH : [...PLAYED_WITH, ...PORT_PLAYED_WITH]) files.push(path.join(root, 'scripts', 'port-spec', name));
  files.push(...helpersOf(root, 'ui'));
  for (const file of files) hash.update(path.basename(file)).update(fs.readFileSync(file));
  return hash.digest('hex').slice(0, 16);
}

/** Says whether a spec is the one that was played. */
export function textKey(file) {
  return fs.existsSync(file) ? createHash('sha256').update(fs.readFileSync(file)).digest('hex').slice(0, 16) : null;
}

/** The same for a file by its name in the rig. One in Rust also has its seeds and the program around it. */
function specKey(root, spec) {
  const file = path.join(root, fileOf(spec));
  return isRust(spec) ? rustTextKey(root, file) : textKey(file);
}

/** The build and how it was played: a pass without the app's name, or a step that had 5 seconds, counts only there. */
export function runKey(build, settings) {
  return [build, ...Object.keys(settings).sort()].join(' ');
}

/** One run at a time in a checkout: two would write one file of results, and have six workers. Gives back the end. */
export function takeTurn(folder) {
  const file = path.join(folder, 'running.txt');
  fs.mkdirSync(folder, { recursive: true });
  const write = () => fs.writeFileSync(file, String(process.pid), { flag: 'wx' });
  try {
    write();
  } catch (error) {
    if (error.code !== 'EEXIST') throw error;
    const other = Number(fs.readFileSync(file, 'utf8'));
    if (isRunning(other)) throw new Error(`Another run is going on, process ${other}. Wait for it, or delete ${file} if it is no run.`);
    fs.rmSync(file, { force: true });
    write();
  }
  return () => fs.rmSync(file, { force: true });
}

function isRunning(pid) {
  if (!Number.isInteger(pid) || pid <= 0) return false;
  try {
    // 0 is no signal. It only asks.
    process.kill(pid, 0);
    return true;
  } catch (error) {
    return error.code === 'EPERM';
  }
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
      let played;
      try {
        played = JSON.parse(line);
      } catch {
        // A run that was ended while it wrote leaves half a line. Its file is played again.
        continue;
      }
      // A file that was played again has a later line.
      files.set(played.spec, played);
    }
  }

  function write() {
    const lines = [...files.values()].map((played) => `${JSON.stringify(played)}\n`);
    fs.mkdirSync(output, { recursive: true });
    fs.writeFileSync(casesFile, lines.join(''));
  }

  reload();
  return {
    reload,
    has: (spec) => files.has(spec),
    /** True when this very text of a spec was played, and not one from before it was changed. */
    isPlayed: (root, spec) => files.has(spec) && files.get(spec).text === specKey(root, spec),
    casesOf: (spec) => files.get(spec)?.cases ?? null,
    /** Forgets what another build of this tier gave. */
    useBuild(tier, key) {
      const builds = fs.existsSync(buildsFile) ? JSON.parse(fs.readFileSync(buildsFile, 'utf8')) : {};
      if (builds[tier] === key) return;
      for (const spec of [...files.keys()]) if (spec.startsWith(`${tier}/`)) files.delete(spec);
      write();
      if (tier === 'ui') fs.rmSync(path.join(output, 'drawn.txt'), { force: true });
      fs.writeFileSync(buildsFile, `${JSON.stringify({ ...builds, [tier]: key })}\n`);
    },
    /** Before files are played, so what an earlier run found never stands for one that did not come about. */
    forget(specs) {
      for (const spec of specs) files.delete(spec);
      write();
    },
  };
}

/** The names of the cases of some files, without playing one. */
export function listCases(root, all) {
  const names = new Map(all.map((spec) => [spec, isRust(spec) ? rustCases(root, spec) : []]));
  const specs = all.filter((spec) => !isRust(spec));
  if (specs.length === 0) return names;
  const output = path.join(root, 'dist', 'port-spec', 'listed');
  fs.mkdirSync(output, { recursive: true });
  const list = path.join(output, `files-${process.pid}.json`);
  fs.writeFileSync(list, JSON.stringify(specs.map(fileOf)));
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
