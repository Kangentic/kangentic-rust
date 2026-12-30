// The files that turn the addresses of a crash report into names and lines. `kangentic-app package` keeps them in
// target/ship/symbols/<version>-<commit>, and none of them is in the installer.
//
//   node scripts/port-symbols.mjs check [folder]            fails when a program, its names, their number or the commit is missing,
//                                                           and when a program names the home folder of whoever built it
//   node scripts/port-symbols.mjs names <report> [folder]   prints the stacks of a report or a dump with their names
//   node scripts/port-symbols.mjs upload [folder]           for whoever publishes a release. Nobody runs it here
//
// Without a folder it takes the newest one. `upload` fails, and never skips, as the original's build does
// (.claude/rules/release-gates-fail-loudly.md). It checks first, and then wants every number back from the server's own tool.
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import { createRequire } from 'node:module';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const CHECKOUT = path.join(path.dirname(fileURLToPath(import.meta.url)), '..');

/** What a release of each system has names for, called as in the list beside them. */
export const NEEDED = {
  windows: ['kangentic-app', 'agent-hook', 'kangentic_chromium_pane', 'page'],
  macos: ['kangentic-app', 'agent-hook', 'kangentic-chromium', 'page'],
  linux: ['kangentic-app', 'agent-hook', 'kangentic-chromium', 'page'],
};

/** Each has to be said. None has a default, because a wrong project would take the files without a word. */
const FOR_UPLOAD = {
  KANGENTIC_SENTRY_TOKEN: 'a token that may upload debug files',
  KANGENTIC_SENTRY_ORG: 'the organization',
  KANGENTIC_SENTRY_PROJECT: 'the project of the Rust app',
};

export function newestFolder(symbols) {
  const folders = fs.existsSync(symbols) ? fs.readdirSync(symbols).map((name) => path.join(symbols, name)) : [];
  const built = folders.filter((folder) => fs.existsSync(path.join(folder, 'symbols.json')));
  const time = (folder) => fs.statSync(path.join(folder, 'symbols.json')).mtimeMs;
  const newest = built.sort((one, other) => time(other) - time(one))[0];
  if (!newest) throw new Error(`no build has kept its names in ${symbols}. Run: cargo run -p kangentic-app -- package`);
  return newest;
}

/** The programs that have to be there. A list of an unknown system fails, and does not pass for having none. */
export function neededFor(list) {
  const needed = NEEDED[list.system];
  if (!needed) throw new Error(`nobody said what a release of ${list.system} needs`);
  return needed;
}

/**
 * Whether a program holds this folder in its bytes. C code on Windows also writes its file names with two bytes a letter, and Windows
 * does not tell large letters from small ones. A longer name is another one: `/root_wrapper.rs` is in no `/root`.
 */
export function namesFolder(bytes, folder) {
  const isWindows = /^[a-z]:/i.test(folder);
  // One letter for each byte, so a program of any size and with any bytes can be compared without case.
  const plain = (buffer) => (isWindows ? buffer.toString('latin1').toLowerCase() : buffer);
  const program = plain(bytes);
  const spellings = [folder, folder.replaceAll('\\', '/'), folder.replaceAll('\\', '\\\\')];
  return spellings.some((text) => ['utf8', 'utf16le'].some((encoding) => {
    const wanted = plain(Buffer.from(text, encoding));
    for (let at = program.indexOf(wanted); at >= 0; at = program.indexOf(wanted, at + 1)) {
      const next = program.slice(at + wanted.length, at + wanted.length + 1).toString('latin1');
      if (!/[\w.-]/.test(next)) return true;
    }
    return false;
  }));
}

/** People install these programs, and a home folder has the name of a person in it. */
export function checkBuilder(folder, list, home = os.homedir()) {
  const telling = list.files.filter((file) => namesFolder(fs.readFileSync(path.join(folder, file.program)), home));
  if (telling.length > 0) throw new Error(`the home folder of this computer is written into ${telling.map((file) => file.name).join(', ')}`);
}

export function uploadSettings(env) {
  if (env.KANGENTIC_SENTRY_UPLOAD?.trim() !== '1') {
    throw new Error('KANGENTIC_SENTRY_UPLOAD is not 1. A computer that only holds a token uploads nothing');
  }
  const missing = Object.entries(FOR_UPLOAD).filter(([name]) => !env[name]?.trim());
  if (missing.length > 0) throw new Error(missing.map(([name, what]) => `${name} is missing: ${what}`).join('\n'));
  return {
    token: env.KANGENTIC_SENTRY_TOKEN.trim(),
    org: env.KANGENTIC_SENTRY_ORG.trim(),
    project: env.KANGENTIC_SENTRY_PROJECT.trim(),
  };
}

/** The first 36 letters are the number. What Windows has behind it counts the links, and tools write it in two ways. */
const numberOf = (text) => String(text).toLowerCase().slice(0, 36);

/** `run` starts the server's own tool, and a test gives another. */
export async function upload({ folder, list, env, check = checkRelease, run }) {
  const settings = uploadSettings(env);
  check(folder, list);
  const numbers = list.files.map((file) => file.number);
  const result = await run(settings, [folder, ...numbers.flatMap((number) => ['--id', number]), '--require-all', '--wait']);
  if (result?.uploaded !== true) throw new Error('the upload took no file');
  const failed = (result.files ?? []).filter((file) => ['error', 'not_found'].includes(file.state));
  const taken = new Set(result.files?.filter((file) => !failed.includes(file)).map((file) => numberOf(file.debugId)));
  const left = list.files.filter((file) => !taken.has(numberOf(file.number)));
  if (failed.length > 0 || left.length > 0) {
    const names = [...failed.map((file) => `${file.name}: ${file.state}`), ...left.map((file) => `${file.name}: not taken`)];
    throw new Error(`the upload is not whole. ${names.join(', ')}`);
  }
  return list.files.map((file) => file.name);
}

function tool(...words) {
  const ended = spawnSync('cargo', ['run', '--quiet', '-p', 'kangentic-symbols', '--', ...words], { cwd: CHECKOUT, stdio: 'inherit' });
  if (ended.status !== 0) throw new Error(`kangentic-symbols ${words[0]} said no`);
}

const checkWithTool = (folder, needed) => tool('check', folder, ...needed);

/** All that has to be true of a build before anybody gets it. */
export function checkRelease(folder, list, withTool = checkWithTool, home = os.homedir()) {
  withTool(folder, neededFor(list));
  checkBuilder(folder, list, home);
}

/** As `uploadNativeDebugFiles` of scripts/build.js calls it. */
async function runSentry({ token, org, project }, words) {
  const { createSentrySDK } = createRequire(import.meta.url)('sentry');
  const sentry = createSentrySDK({ token, org, project, limitToTarget: false, env: { ...process.env, SENTRY_CLI_NO_TELEMETRY: '1' } });
  return sentry.run('debug-files', 'upload', ...words);
}

async function main([command, ...words]) {
  const target = process.env.CARGO_TARGET_DIR ?? path.join(CHECKOUT, 'target');
  const report = command === 'names' ? words.shift() : undefined;
  const folder = path.resolve(words[0] ?? newestFolder(path.join(target, 'ship', 'symbols')));
  const list = JSON.parse(fs.readFileSync(path.join(folder, 'symbols.json'), 'utf8'));
  console.error(`port-symbols: ${folder}`);
  if (command === 'check') {
    checkRelease(folder, list);
    console.log('port-symbols: every program has its names');
  } else if (command === 'names' && report) {
    tool('names', folder, path.resolve(report));
  } else if (command === 'upload') {
    const names = await upload({ folder, list, env: process.env, run: runSentry });
    console.log(`port-symbols: uploaded the names of ${names.join(', ')}`);
  } else {
    throw new Error('say check, names <report> or upload');
  }
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main(process.argv.slice(2)).catch((error) => {
    console.error(`port-symbols: ${error.message}`);
    process.exit(1);
  });
}
