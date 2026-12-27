// Plays the checks of the browser pane in the test container, with the Chromium that crates/main/browser/chromium/chromium.json names.
//
//   node scripts/port-box/chromium.mjs [checks]    all of them when none is named: lint, basics, edges, profiles, overlaps,
//                                                  own, certificate, session, media, hang, crash, soak
//   node scripts/port-box/chromium.mjs electron    the files of `media` in the Electron of 0.74.0, to compare
//
// It plays the last commit, and waits for its turn as port-box.mjs does. The archive comes from scripts/port-chromium.mjs,
// which gets it once. Each check prints into dist/port-chromium, and `media` and `certificate`
// leave pictures of what a person sees there.
// The files of `media` and `electron` need an ffmpeg on this computer. No check makes a sound.
import { execFileSync, spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { containers, takeSources } from '../port-box.mjs';
import { archiveIn, readPin, toolsFolder } from '../port-chromium.mjs';
import { memoryGate } from '../port-memory.mjs';
import { BASE, NAME, openDocker } from './docker.mjs';
import { openMachine } from './machine.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
const SYSTEM = 'linux_x86_64';
const CHECKS = ['lint', 'basics', 'edges', 'profiles', 'overlaps', 'own', 'certificate', 'session', 'media', 'hang', 'crash', 'soak'];

export function readChecks(words) {
  if (words.length === 1 && words[0] === 'electron') return words;
  const unknown = words.find((word) => !CHECKS.includes(word));
  if (unknown) throw new Error(`port-box: there is no check ${unknown}. Use ${CHECKS.join(', ')}, or electron alone`);
  return words.length > 0 ? words : CHECKS;
}

/** What a run prints and draws. It removes its own from before, and `electron` leaves the answers it is compared with. */
export const outputsOf = (checks) => ['results.txt', ...checks.flatMap((name) => [`${name}.txt`, ...({ media: ['seen'], certificate: ['seen-certificate'], electron: ['seen-electron'] }[name] ?? [])])];

const git = (...args) => execFileSync('git', ['-C', ROOT, ...args], { encoding: 'utf8' }).trim();

async function main() {
  const checks = readChecks(process.argv.slice(2));
  const machine = openMachine();
  let folder;
  const removeFolder = () => { if (folder) fs.rmSync(folder, { recursive: true, force: true }); };
  const docker = openDocker({
    pause: (milliseconds) => Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, milliseconds),
    waitForMemory: memoryGate({ needed: 12 * 1024 ** 3, longest: Infinity }),
    stopped: () => { removeFolder(); machine.giveBack(); process.exit(130); },
  });
  const whyNot = docker.whyNot();
  if (whyNot) throw new Error(whyNot);
  if (git('status', '--porcelain', '--untracked-files=no') !== '') throw new Error('port-box: commit first. The container gets the last commit');
  const commit = git('rev-parse', 'HEAD');
  const setup = fs.readFileSync(path.join(ROOT, 'scripts', 'port-box', 'setup.sh'), 'utf8').replaceAll('\r\n', '\n');
  // As port-box.mjs names it.
  const image = `${NAME}:${createHash('sha256').update(BASE).update(setup).digest('hex').slice(0, 12)}`;
  if (!docker.hasImage(image)) throw new Error('port-box: there is no image yet. node scripts/port-box.mjs test chromium-pane makes it');

  const { version, archives } = readPin();
  const isElectron = checks[0] === 'electron';
  const archive = isElectron ? undefined : await archiveIn(path.join(toolsFolder(), 'cef', 'archives'), archives[SYSTEM]);
  const results = path.join(ROOT, 'dist', 'port-chromium');
  for (const name of outputsOf(checks)) fs.rmSync(path.join(results, name), { recursive: true, force: true });
  fs.mkdirSync(results, { recursive: true });
  folder = fs.mkdtempSync(path.join(os.tmpdir(), `${NAME}-chromium-`));
  const stopWatching = machine.watch();
  try {
    const files = { bundle: path.join(folder, 'source.bundle') };
    git('bundle', 'create', '--quiet', files.bundle, 'HEAD');
    const takes = [[files.bundle, '/box/in/source.bundle']];
    if (archive) takes.push([archive, `/box/in/${path.basename(archive)}`]);
    if (isElectron || checks.includes('media')) {
      const media = path.join(folder, 'media');
      const made = spawnSync(process.execPath, [path.join(ROOT, 'scripts', 'port-chromium', 'media.mjs'), media], { encoding: 'utf8', windowsHide: true });
      if (made.status !== 0) throw new Error(`port-box: the media files could not be made. ${made.stderr}`);
      takes.push([media, '/box/in/media']);
    }
    console.log(`== playing commit ${commit} with ${isElectron ? 'the Electron of 0.74.0' : version}`);
    const { packages } = containers({ image, commit, wishes: { what: 'test', inside: [] }, files });
    if (await docker.inContainer(packages) !== 0) throw new Error('port-box: the packages could not be fetched. The reason is above');
    const status = await docker.inContainer({
      image,
      command: ['bash', '-lc', `${takeSources(commit)}\nexec bash scripts/port-chromium/check.sh ${checks.join(' ')}`],
      takes,
      gives: [['/box/out/.', results]],
    });
    console.log(`${status === 0 ? 'every check passed' : 'a check failed'}. What each printed: ${path.relative(ROOT, results)}`);
    return status ?? 2;
  } finally {
    stopWatching();
    machine.end();
    removeFolder();
  }
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    process.exitCode = await main();
  } catch (error) {
    console.error(error instanceof Error ? error.message : String(error));
    process.exitCode = 2;
  }
}
