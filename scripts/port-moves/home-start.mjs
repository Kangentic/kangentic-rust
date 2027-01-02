/**
 * A copy of the app in the user's home folder, and whether Chromium shuts its pages in there. An update without a password needs that.
 *
 *   xvfb-run -a node scripts/port-moves/home-start.mjs <folder with the deb>
 *
 * Ubuntu lets a program shut itself in only with a profile of AppArmor or through a helper that belongs to root. A copy at home has
 * neither. So this starts one in each way that could help, and looks at what the kernel says of the process that draws the page. A
 * container has no AppArmor of its own, and this installs a package and ends programs, so it runs on a computer of GitHub only.
 *
 * It fails when the helper of the installed app does not shut the copy in, because that is the way the app takes. It also fails when this
 * computer does not hold programs back, and when the copy without any help starts too. It would prove nothing then.
 */
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import process from 'node:process';
import { environmentOf } from '../port-bench/app-window.mjs';
import { sleep } from '../port-bench/cdp.mjs';
import { namesOfThePort } from '../port-old-app.mjs';

const RESTRICTION = '/proc/sys/kernel/apparmor_restrict_unprivileged_userns';
const LONGEST_START_MS = 60_000;
/** A page that dies at once is none. */
const SETTLES_MS = 4_000;

if (process.env.GITHUB_ACTIONS !== 'true' || process.platform !== 'linux') throw new Error('port-moves: this installs a package, so it runs on a Linux computer of GitHub only');
if (process.getuid() === 0) throw new Error('port-moves: root may do what a person may not, so this runs as somebody else');
const [given] = process.argv.slice(2);
const debs = fs.readdirSync(given, { recursive: true }).filter((name) => name.endsWith('.deb'));
assert.equal(debs.length, 1, `one deb in ${given}: ${debs.join(', ')}`);
const deb = path.resolve(given, debs[0]);

const { product, command } = namesOfThePort();
const installed = `/usr/lib/${product}`;
const helper = `${installed}/chromium/chrome-sandbox`;
const home = fs.mkdtempSync(path.join(os.homedir(), 'home-start-'));
const copy = path.join(home, 'copy', 'usr', 'lib', product);
/** Stands in for an installed program with a profile, which starts the copy. */
const starter = '/usr/local/bin/home-starter';
const say = (text) => console.log(`== ${text}`);
const asRoot = (...words) => execFileSync('sudo', words, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'inherit'] });

/** A page that is shut in hides what it is from its own user, so root reads it. A process can end in between. */
function read(...words) {
  try {
    return execFileSync('sudo', words, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }).replaceAll('\0', ' ').trim();
  } catch {
    return '';
  }
}

function processesIn(folder) {
  return fs.readdirSync('/proc').filter((name) => /^\d+$/.test(name)).flatMap((pid) => {
    const program = read('readlink', `/proc/${pid}/exe`);
    if (!program.startsWith(`${folder}/`)) return [];
    const words = read('cat', `/proc/${pid}/cmdline`);
    const isOfChromium = program.startsWith(`${folder}/chromium/`);
    return [{
      pid,
      kind: isOfChromium ? /--type=([\w-]+)/.exec(words)?.[1] ?? 'browser' : path.basename(program),
      noSandbox: words.includes('--no-sandbox'),
      seccomp: /^Seccomp:\s*(\d)/m.exec(read('cat', `/proc/${pid}/status`))?.[1] ?? '?',
      pids: read('readlink', `/proc/${pid}/ns/pid`),
      users: read('readlink', `/proc/${pid}/ns/user`),
      profile: read('cat', `/proc/${pid}/attr/current`),
    }];
  });
}

/** Whether a page is there, and every page is in a world of its own with its calls filtered. */
function isShutIn(processes) {
  const browser = processes.find(({ kind }) => kind === 'browser');
  const pages = processes.filter(({ kind }) => kind === 'renderer');
  return browser !== undefined && pages.length > 0 && processes.every(({ noSandbox }) => !noSandbox)
    && pages.every(({ seccomp, pids }) => seccomp === '2' && pids !== '' && pids !== browser.pids);
}

async function endAll(folder) {
  for (let round = 0; round < 10; round += 1) {
    const left = processesIn(folder);
    if (left.length === 0) return;
    for (const { pid } of left) read('kill', '-9', pid);
    await sleep(500);
  }
  throw new Error(`what runs in ${folder} does not end`);
}

/** Starts a program of `folder`, and gives whether its page is shut in. */
async function startsShutIn(name, folder, { env = {}, through = [] } = {}) {
  const data = path.join(home, `data-${name.replaceAll(/\W+/g, '-')}`);
  fs.mkdirSync(data);
  const log = path.join(home, `${path.basename(data)}.log`);
  const output = fs.openSync(log, 'w');
  const [program, ...words] = [...through, path.join(folder, command)];
  const given = { ...environmentOf(data), ...env };
  if (!('CHROME_DEVEL_SANDBOX' in env)) delete given.CHROME_DEVEL_SANDBOX;
  const child = spawn(program, words, { env: given, stdio: ['ignore', output, output] });
  let code;
  child.once('exit', (number, signal) => { code = signal ?? number; });
  child.once('error', (error) => { code = error.message; });
  const since = Date.now();
  while (Date.now() - since < LONGEST_START_MS && code === undefined && !isShutIn(processesIn(folder))) await sleep(500);
  await sleep(SETTLES_MS);
  const processes = processesIn(folder);
  const result = isShutIn(processes);
  say(`${name}: ${result ? 'shut in' : 'NOT shut in'} after ${Math.round((Date.now() - since) / 1000)} s, its program ${code === undefined ? 'runs' : `ended with ${code}`}`);
  console.table(processes);
  if (!result) console.log(fs.readFileSync(log, 'utf8').split('\n').slice(-40).join('\n'));
  await endAll(folder);
  return result;
}

const restriction = fs.existsSync(RESTRICTION) ? fs.readFileSync(RESTRICTION, 'utf8').trim() : 'missing';
assert.equal(restriction, '1', `${RESTRICTION} is ${restriction}, so this computer holds no program back`);

asRoot('apt-get', 'install', '-y', '-qq', deb);
assert.equal(fs.statSync(helper).mode & 0o7777, 0o4755, 'the helper of the installed app runs as root');
execFileSync('dpkg-deb', ['--extract', deb, path.join(home, 'copy')]);
// Chromium takes the one beside it first, and ends when that one does not belong to root.
fs.rmSync(path.join(copy, 'chromium', 'chrome-sandbox'));

const withHelper = { env: { CHROME_DEVEL_SANDBOX: helper } };
const results = {};
results.installed = await startsShutIn('the installed app', installed);
results.alone = await startsShutIn('a copy without help', copy);
results.helper = await startsShutIn('a copy with the helper of the installed app', copy, withHelper);

// As the deb of the original has it, for a program that starts the copy.
asRoot('cp', '/usr/bin/env', starter);
const profile = path.join(home, 'home-starter');
fs.writeFileSync(profile, `abi <abi/4.0>,\ninclude <tunables/global>\n\nprofile home-starter ${starter} flags=(unconfined) {\n  userns,\n}\n`);
asRoot('apparmor_parser', '--replace', profile);
results.profile = await startsShutIn('a copy that a program with a profile starts', copy, { through: [starter] });

say(JSON.stringify(results));
fs.rmSync(home, { recursive: true, force: true });
assert.equal(results.installed, true, 'the installed app itself is shut in, or this script cannot tell');
assert.equal(results.alone, false, 'a copy without help does not start, or this proves nothing');
assert.equal(results.helper, true, 'the helper of the installed app does not shut in a copy in the home folder, and the app has no other way');
say(`a copy in the home folder is shut in through the helper of the installed app. A profile of AppArmor would ${results.profile ? 'do it too' : 'not do it'}`);
