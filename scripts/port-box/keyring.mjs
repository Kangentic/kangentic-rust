// The place where a Linux desktop keeps passwords, for a check that needs one.
import { execFileSync, spawn } from 'node:child_process';
import { setTimeout as sleep } from 'node:timers/promises';

/** The keyring of a person who is signed in. Without one the first Chromium asks for a password, over everything. */
export async function openKeyring(log, env = process.env) {
  const keyring = spawn('gnome-keyring-daemon', ['--foreground', '--unlock', '--components=secrets'], { env, stdio: ['pipe', log, log] });
  keyring.stdin.end('test');
  for (let turn = 0; turn < 100; turn += 1) {
    await sleep(100);
    const names = execFileSync('dbus-send', ['--session', '--print-reply', '--dest=org.freedesktop.DBus', '/', 'org.freedesktop.DBus.ListNames'], { env, encoding: 'utf8' });
    if (names.includes('org.freedesktop.secrets')) return keyring;
  }
  keyring.kill();
  throw new Error('the keyring does not open');
}
