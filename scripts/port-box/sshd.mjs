/**
 * An SSH server for the test container, which is its own host: it listens on 127.0.0.1 there and signs in the one
 * user. It runs as that user, because nothing in the container is root. So a program on this "computer" and one on
 * the "host" see the same disk, and are told apart by their home folder only.
 */
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { isTestBox } from '../port-spec/box.mjs';

export const SSH_USER = 'dev';
/** `setup.sh` gives it to the user. It opens nothing outside of the container. */
export const SSH_PASSWORD = 'port-box';

/** What `sshd` reads. `folder` holds its own key and its number. */
export function serverSettings({ folder, port, password = true }) {
  return [
    `Port ${port}`,
    'ListenAddress 127.0.0.1',
    `HostKey ${folder}/host_key`,
    `PidFile ${folder}/sshd.pid`,
    'PubkeyAuthentication yes',
    `PasswordAuthentication ${password ? 'yes' : 'no'}`,
    'KbdInteractiveAuthentication no',
    // PAM asks for root. Without it the server looks the password up in /etc/passwd.
    'UsePAM no',
    // The folders above the home are root's, and the ones a test makes are open to all.
    'StrictModes no',
    'Subsystem sftp internal-sftp',
    '',
  ].join('\n');
}

async function answers(port) {
  return new Promise((resolve) => {
    const socket = net.connect(port, '127.0.0.1');
    const say = (is) => { socket.destroy(); resolve(is); };
    socket.setTimeout(1000, () => say(false));
    socket.once('data', (text) => say(String(text).startsWith('SSH-')));
    socket.once('error', () => say(false));
  });
}

/**
 * Starts the server. `start` and `stop` can follow each other, for a host that goes away and comes back: it keeps its
 * key. `newKey` gives it another one, as a host that was set up again has.
 */
export async function openSshServer({ folder, port = 2222, password }) {
  if (!isTestBox()) throw new Error('An SSH server runs in the test container only: scripts/port-box.mjs');
  fs.mkdirSync(folder, { recursive: true, mode: 0o700 });
  const log = path.join(folder, 'sshd.log');
  const settings = path.join(folder, 'sshd_config');
  let server;

  const newKey = () => {
    for (const file of ['host_key', 'host_key.pub']) fs.rmSync(path.join(folder, file), { force: true });
    execFileSync('ssh-keygen', ['-q', '-t', 'ed25519', '-N', '', '-f', path.join(folder, 'host_key')]);
  };
  const start = async () => {
    fs.writeFileSync(settings, serverSettings({ folder, port, password }));
    const out = fs.openSync(log, 'a');
    server = spawn('/usr/sbin/sshd', ['-D', '-e', '-f', settings], { stdio: ['ignore', out, out] });
    fs.closeSync(out);
    for (let tries = 0; tries < 100; tries += 1) {
      if (await answers(port)) return;
      if (server.exitCode !== null) break;
      await new Promise((resolve) => { setTimeout(resolve, 100); });
    }
    throw new Error(`The SSH server did not start: ${fs.readFileSync(log, 'utf8')}`);
  };
  /** The server itself. A connection that is open has a process of its own and stays. */
  const stop = () => new Promise((resolve) => {
    if (!server || server.exitCode !== null || server.signalCode !== null) { resolve(); return; }
    server.once('exit', () => resolve());
    server.kill('SIGTERM');
  });
  /** Every open connection too, as when the network is gone. */
  const cut = async () => {
    await stop();
    // The processes of the server are all named so, and this container has no other server.
    try { execFileSync('pkill', ['-KILL', '-x', 'sshd']); } catch { /* there was none */ }
  };

  newKey();
  await start();
  return { address: `ssh://${SSH_USER}@127.0.0.1:${port}`, port, folder, log, start, stop, cut, newKey };
}

/** Lets the user of the container sign in to the server with a key and without a question. */
export function trustServer(server, home = '/home/dev') {
  const folder = path.join(home, '.ssh');
  fs.mkdirSync(folder, { recursive: true, mode: 0o700 });
  const key = path.join(folder, 'id_ed25519');
  if (!fs.existsSync(key)) execFileSync('ssh-keygen', ['-q', '-t', 'ed25519', '-N', '', '-f', key]);
  fs.copyFileSync(`${key}.pub`, path.join(folder, 'authorized_keys'));
  const [type, value] = fs.readFileSync(path.join(server.folder, 'host_key.pub'), 'utf8').split(' ');
  fs.writeFileSync(path.join(folder, 'known_hosts'), `[127.0.0.1]:${server.port} ${type} ${value.trim()}\n`);
}
