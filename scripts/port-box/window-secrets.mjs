// Saved sign-ins on Linux, between Electron 45 and the port: what one of them saves, the other reads. With GNOME's keyring,
// where each makes the app's password once, and without any keyring.
//
//   node scripts/port-box/window-secrets.mjs <the example program secret_round_trip>
//
// window.mjs starts it, in the container only, on a message bus of its own.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import { createRequire } from 'node:module';
import os from 'node:os';
import path from 'node:path';
import { isTestBox } from '../port-spec/box.mjs';
import { openKeyring } from './keyring.mjs';

// It would write into the keyring of the person at this computer.
if (!isTestBox()) throw new Error('This runs in the test container only: node scripts/port-box.mjs window secrets');

const program = path.resolve(process.argv[2]);
const electron = createRequire(import.meta.url)('electron');
const home = fs.mkdtempSync(path.join(os.tmpdir(), 'secrets-'));
const TEXT = 'ghp_abc123 é, longer than one block';

const port = {
  seal: (env, app, file) => execFileSync(program, ['seal', app, file, TEXT], { env }),
  open: (env, app, file) => execFileSync(program, ['open', app, file], { env, encoding: 'utf8' }).trimEnd(),
};
// The container has no sandbox for Chromium.
const start = (env, ...words) => execFileSync(electron, ['--no-sandbox', 'scripts/port-box/electron-secrets.cjs', ...words], {
  env, stdio: ['ignore', 'ignore', 'inherit'], timeout: 60_000,
});
const original = {
  seal: (env, app, file) => start(env, 'seal', app, file, TEXT),
  open: (env, app, file) => {
    start(env, 'open', app, file);
    return fs.readFileSync(`${file}.text`, 'utf8');
  },
};

const failed = [];
function check(name, work) {
  try {
    work();
    console.log(`passed  ${name}`);
  } catch (error) {
    failed.push(name);
    console.log(`FAILED  ${name}: ${error.message}`);
  }
}

/** `tag` is what every secret begins with. Each way has an app of its own, so each side makes a password once. */
function bothWays(where, env, tag) {
  for (const [from, to, about] of [[original, port, 'Electron saves, the port reads'], [port, original, 'the port saves, Electron reads']]) {
    check(`${where}: ${about}`, () => {
      const app = `Round trip ${about.slice(0, 8)}`;
      const file = path.join(home, `${where} ${about}`.replaceAll(/\W+/g, '-'));
      from.seal(env, app, file);
      assert.equal(fs.readFileSync(file).subarray(0, 3).toString(), tag, 'the tag');
      assert.equal(to.open(env, app, file), TEXT);
      // The second time each finds the password that is there.
      from.seal(env, app, file);
      assert.equal(from.open(env, app, file), TEXT);
    });
  }
}

/** What Electron begins a secret with there. */
function tagOfElectron(there) {
  const file = path.join(home, 'tag');
  original.seal(there, 'Round trip tag', file);
  const tag = fs.readFileSync(file).subarray(0, 3).toString();
  console.log(`  Electron saves ${tag} with XDG_CURRENT_DESKTOP=${there.XDG_CURRENT_DESKTOP ?? ''}`);
  return tag;
}

const env = { ...process.env, HOME: home, XDG_CURRENT_DESKTOP: 'GNOME' };
const keyring = await openKeyring('inherit', env);
try {
  bothWays('with a keyring', env, 'v11');
  // Chromium asks which desktop this is before it asks for a keyring. What Electron does there is what counts.
  for (const [where, desktop] of [['a keyring and no named desktop', undefined], ['a keyring and a desktop Chromium does not know', 'sway']]) {
    const there = { ...env, XDG_CURRENT_DESKTOP: desktop };
    bothWays(where, there, tagOfElectron(there));
  }
} finally {
  keyring.kill();
}
// A bus with nobody on it would start a keyring by itself.
bothWays('without a keyring', { ...env, DBUS_SESSION_BUS_ADDRESS: `unix:path=${path.join(home, 'no-bus')}` }, 'v10');

fs.rmSync(home, { recursive: true, force: true });
if (failed.length > 0) {
  console.log(`${failed.length} failed: ${failed.join('; ')}`);
  process.exitCode = 1;
}
