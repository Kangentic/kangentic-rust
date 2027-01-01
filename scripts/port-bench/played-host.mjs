/**
 * The real terminal host with agents that are no programs (`serve` in `crates/main/pty/host/examples/host_replay.rs`), for a
 * window whose core may start no agent. The page's script (`played-agents.mjs`) tells it what the core would.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import readline from 'node:readline';
import { liveDataFolders, homeFolders, refuseLiveFolder } from './programs.mjs';

const READY_MS = 20_000;

/** It ends with its input, so also when this script is gone. */
export async function startPlayedHost(executable, home, logFile) {
  const { data } = homeFolders(home);
  refuseLiveFolder(fs.realpathSync(data), liveDataFolders());
  const log = fs.openSync(logFile, 'a');
  const child = spawn(executable, ['serve', data], { stdio: ['pipe', 'pipe', log], windowsHide: true });
  fs.closeSync(log);
  // What is told to a host that has just ended. `ended` says that it has, and nobody else hears of this.
  child.stdin.on('error', () => {});
  const ended = new Promise((resolve) => { child.once('close', resolve); });
  /** When each key reached its terminal, in Unix milliseconds. */
  let keys = [];
  await new Promise((resolve, reject) => {
    const timer = setTimeout(() => {
      child.kill();
      reject(new Error('the played terminal host did not start'));
    }, READY_MS);
    child.once('error', reject);
    void ended.then(() => reject(new Error('the played terminal host ended at once')));
    readline.createInterface({ input: child.stdout }).on('line', (line) => {
      if (line === 'ready') {
        clearTimeout(timer);
        resolve();
      } else if (line.startsWith('key ')) keys.push(Number(line.slice(4)));
    });
  });
  const tell = (what) => child.stdin.write(`${what}\n`);
  return {
    pid: child.pid,
    tell: (what) => tell(JSON.stringify(what)),
    /** Before the page's script runs. */
    listenTo: async (page) => {
      page.socket.on('message', (data) => {
        const message = JSON.parse(data.toString());
        if (message.method === 'Runtime.bindingCalled' && message.params.name === '__tellHost') tell(message.params.payload);
      });
      await page.send('Runtime.enable');
      await page.send('Runtime.addBinding', { name: '__tellHost' });
    },
    takeKeys: () => {
      const taken = keys;
      keys = [];
      return taken;
    },
    stop: async () => {
      child.stdin.end();
      await ended;
    },
  };
}
