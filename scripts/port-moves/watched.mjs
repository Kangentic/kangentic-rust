/**
 * Plays `windows.mjs` and watches it from outside, because GitHub keeps no log of a job that it had to stop, or whose computer it
 * lost. So this ends before that, and says at once what it sees.
 *
 *   node scripts/port-moves/watched.mjs <the words of windows.mjs>
 *
 * When the trial says nothing for a while, it tells what the trial does, which programs are new since the start, with their age and
 * their processor time, and keeps a picture of the screen. Everybody can read the log. So it has what a program was started with only
 * for those that the trial started, because GitHub's own can have a token there.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import process from 'node:process';
import { fileURLToPath } from 'node:url';
import { commandLineOf, readProcesses } from '../port-bench/system.mjs';
import { powershell, quote } from '../port-sign-windows.mjs';
import { tellLogs } from './feed.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
const TRIAL = path.join(ROOT, 'scripts', 'port-moves', 'windows.mjs');
const PICTURES = path.join(ROOT, 'dist', 'port-moves', 'pictures');
/** The whole of it takes 10 minutes, and its longest step without a word about 90 seconds. */
const LONGEST_TRIAL_MS = 25 * 60_000;
const LONGEST_SILENCE_MS = 120_000;
const LOOK_EVERY_MS = 30_000;
const LONGEST_WORDS = 240;

if (process.env.GITHUB_ACTIONS !== 'true' || process.platform !== 'win32') throw new Error('port-moves: this installs programs, so it runs on a Windows computer of GitHub only');

const home = fs.mkdtempSync(path.join(os.tmpdir(), 'moves-'));
const before = new Set(readProcesses().map(({ pid }) => pid));
const startedAt = Date.now();
/** At once, because what goes through `console.log` is lost when a script ends itself. */
const say = (text) => fs.writeSync(1, `== [${Math.round((Date.now() - startedAt) / 1000)} s] ${text}\n`);

/** Its programs write into a pipe of this script. One that outlives the trial then keeps no step of the workflow alive. */
const trial = spawn(process.execPath, [TRIAL, ...process.argv.slice(2), home], { cwd: ROOT, stdio: ['ignore', 'pipe', 'pipe'] });
let heardAt = Date.now();
for (const [from, to] of [[trial.stdout, 1], [trial.stderr, 2]]) {
  from.on('data', (words) => {
    heardAt = Date.now();
    fs.writeSync(to, words);
  });
}

/** The trial and all that it started, or that one of those did. */
function ofTheTrial(all) {
  const found = new Set([trial.pid]);
  for (let known = 0; known < found.size;) {
    known = found.size;
    for (const { pid, parentPid } of all) if (found.has(parentPid)) found.add(pid);
  }
  return found;
}

const newOnes = () => readProcesses().filter(({ pid }) => pid !== 0 && !before.has(pid));

function look(name) {
  const note = path.join(home, 'doing');
  say(`the trial does: ${fs.existsSync(note) ? fs.readFileSync(note, 'utf8') : 'nothing yet'}`);
  // Windows counts from the year 1601, in steps of 100 ns.
  const now = BigInt(Date.now() + 11_644_473_600_000) * 10_000n;
  const ours = ofTheTrial(readProcesses());
  for (const { name: program, pid, parentPid, startedAt: since, cpuMs } of newOnes()) {
    const words = ours.has(pid) ? commandLineOf(pid).slice(0, LONGEST_WORDS) : 'not of the trial';
    say(`  ${program} ${pid} of ${parentPid}, ${Number((now - since) / 10_000_000n)} s old, ${Math.round(cpuMs)} ms busy: ${words}`);
  }
  try {
    fs.mkdirSync(PICTURES, { recursive: true });
    powershell(`Add-Type -AssemblyName System.Drawing, System.Windows.Forms; $size = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
      $picture = New-Object System.Drawing.Bitmap $size.Width, $size.Height; [System.Drawing.Graphics]::FromImage($picture).CopyFromScreen(0, 0, 0, 0, $picture.Size); $picture.Save(${quote(path.join(PICTURES, `${name}.png`))})`, {}, 60_000);
  } catch (error) {
    say(`no picture: ${error.message}`);
  }
}

let looks = 0;
const watch = setInterval(() => {
  const isOver = Date.now() - startedAt > LONGEST_TRIAL_MS;
  if (!isOver && Date.now() - heardAt < LONGEST_SILENCE_MS) return;
  looks += 1;
  look(`silent-${looks}`);
  if (!isOver) return;
  say('still not at its end, so it stops here');
  tellLogs(home, say);
  end(1);
}, LOOK_EVERY_MS);

function end(code) {
  clearInterval(watch);
  trial.kill();
  // This computer of GitHub is gone after the job, and so is all that is left on it.
  process.exit(code);
}

trial.once('error', (error) => { say(error.stack); end(1); });
trial.once('exit', (code, signal) => {
  say(`the trial ended with ${code ?? signal}`);
  // What it wrote last is on its way.
  setTimeout(() => end(code ?? 1), 1_000);
});
