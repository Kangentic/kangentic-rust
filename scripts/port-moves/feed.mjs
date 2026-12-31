/** The server of a release, for the trials of an update: `scripts/port-box/move.mjs`, `scripts/port-box/update.mjs`, `windows.mjs` and `mac.mjs`. */
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import process from 'node:process';
import { FEED_PORT } from '../port-old-app.mjs';
import { feedText } from '../port-release-files.mjs';

/** The server's port, or the one the system gives it for 0. */
export const listen = (server, port) => new Promise((resolve, reject) => {
  server.once('error', reject);
  server.listen(port, '127.0.0.1', () => resolve(server.address().port));
});

const FEEDS = { win32: 'latest.yml', darwin: 'latest-mac.yml', linux: 'latest-linux.yml' };

/** Makes the folder of a release that has nothing newer than `version`. */
export function makeFeed(folder, version) {
  fs.mkdirSync(folder, { recursive: true });
  const files = [{ name: 'nothing', sha512: '', size: 0 }];
  fs.writeFileSync(path.join(folder, FEEDS[process.platform]), feedText({ version, files, date: '2026-01-02T03:04:05.000Z' }));
}

/** Gives out the files of a folder. `asked` has each question, with what it got. */
export async function startFeed(folder) {
  const asked = [];
  const server = http.createServer((request, response) => {
    const name = path.basename(new URL(request.url, 'http://localhost').pathname);
    const file = path.join(folder, name);
    const isThere = name !== '' && fs.existsSync(file);
    asked.push(`${isThere ? 200 : 404} ${name}`);
    if (!isThere) return response.writeHead(404).end();
    response.writeHead(200, { 'content-length': fs.statSync(file).size });
    return fs.createReadStream(file).pipe(response);
  });
  await listen(server, FEED_PORT);
  return { asked, close: () => server.close() };
}

/** The end of each log below a folder, for the reader of a failure. */
export function tellLogs(folder, say = console.log) {
  const logs = fs.readdirSync(folder, { recursive: true }).filter((name) => /\.(?:log|txt)$/.test(name) || name.split(path.sep).includes('logs'));
  for (const name of logs) {
    const file = path.join(folder, name);
    if (fs.statSync(file).isFile()) say(`--- ${name}\n${fs.readFileSync(file, 'utf8').split('\n').slice(-80).join('\n')}`);
  }
}
