/**
 * Serves the page the screen specs load, on this computer only.
 *
 * Usage: node scripts/port-spec/serve.mjs --port <port> --folder <built page> [--core] [--before <script>]...
 *
 * `--core` puts the core of `page-core.mjs` and the `window.__monaco` of `page-editor.mjs` in the page, ahead of its
 * own scripts. A spec adds its mock with `addInitScript`, which runs before both. To look at a page by hand,
 * `--before` puts a script there instead, such as `tests/app/screens/mock-electron-api.js` and then one that seeds it.
 */
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { coreScript } from './page-core.mjs';
import { editorScript } from './page-editor.mjs';
import { readShapes } from './shapes.mjs';
import { readTable } from './table.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');

const TYPES = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.mjs': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.json': 'application/json; charset=utf-8',
  '.svg': 'image/svg+xml',
  '.png': 'image/png',
  '.woff2': 'font/woff2',
  '.ttf': 'font/ttf',
  '.wasm': 'application/wasm',
  '.wav': 'audio/wav',
};

/** The page with scripts ahead of all of its own. */
function withScripts(html, scripts) {
  // A `</script>` inside the text would end it early.
  const elements = scripts.map((script) => `<script>${script.replaceAll('</script', '<\\/script')}</script>`).join('');
  const placed = html.replace(/<head[^>]*>/, (head) => `${head}${elements}`);
  if (placed === html) throw new Error('The page has no <head>');
  return placed;
}

/** What a browser wants to hear before it takes a WebSocket for open (RFC 6455). */
function acceptKey(key) {
  return createHash('sha1').update(`${key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11`).digest('base64');
}

export function startServer({ folder, port = 0, core = false, before = [] }) {
  const root = path.resolve(folder);
  if (!fs.existsSync(path.join(root, 'index.html'))) throw new Error(`There is no page in ${root}`);
  const scripts = before.map((file) => fs.readFileSync(file, 'utf8'));
  if (core) {
    const table = readTable(ROOT);
    scripts.push(coreScript(table, readShapes(ROOT, table)));
    scripts.push(editorScript());
  }
  // Read once: a full run asks for the same few files thousands of times.
  const files = new Map();
  function read(name) {
    if (!files.has(name)) {
      const file = path.join(root, name);
      const isInside = file.startsWith(root + path.sep);
      let body = isInside && fs.existsSync(file) && fs.statSync(file).isFile() ? fs.readFileSync(file) : null;
      if (body && scripts.length > 0 && name === 'index.html') {
        body = Buffer.from(withScripts(body.toString('utf8'), scripts));
      }
      files.set(name, body);
    }
    return files.get(name);
  }
  const server = http.createServer((request, response) => {
    const { pathname } = new URL(request.url ?? '/', 'http://localhost');
    let name;
    try {
      name = decodeURIComponent(pathname).replace(/^\/+/, '') || 'index.html';
    } catch {
      // A `%` with no number after it is the name of no file.
      name = pathname;
    }
    const body = read(name);
    if (!body) {
      response.writeHead(404, { 'content-type': 'text/plain' });
      response.end('Not found');
      return;
    }
    response.writeHead(200, {
      'content-type': TYPES[path.extname(name).toLowerCase()] ?? 'application/octet-stream',
      'content-length': body.length,
      'cache-control': 'no-store',
    });
    response.end(body);
  });
  // A development page asks for its live updates here, again and again until somebody answers, and each refusal is an
  // error in the console of the page. So it gets a line on which nothing comes.
  const quietLines = new Set();
  server.on('upgrade', (request, socket) => {
    quietLines.add(socket);
    socket.on('close', () => quietLines.delete(socket));
    socket.on('error', () => socket.destroy());
    socket.write(['HTTP/1.1 101 Switching Protocols', 'Upgrade: websocket', 'Connection: Upgrade',
      `Sec-WebSocket-Accept: ${acceptKey(request.headers['sec-websocket-key'])}`, '', ''].join('\r\n'));
  });
  return new Promise((resolve, reject) => {
    server.on('error', reject);
    server.listen(port, 'localhost', () => resolve({
      port: server.address().port,
      close: () => new Promise((done) => {
        server.close(() => done());
        server.closeAllConnections();
        for (const line of quietLines) line.destroy();
      }),
    }));
  });
}

function options(name) {
  return process.argv.filter((_, place) => process.argv[place - 1] === name);
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  // Without `await`: Playwright loads this file with `require`, and that takes no file with an await outside a function.
  startServer({
    folder: options('--folder')[0],
    port: Number(options('--port')[0]),
    core: process.argv.includes('--core'),
    before: options('--before'),
  }).then((server) => console.log(`Serving at http://localhost:${server.port}/`));
}
