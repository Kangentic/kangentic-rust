/**
 * A plain static file server for the web build, shared by the `demo` smoke tier and
 * demo/measure.mjs. No framework: the point of the demo is that it boots from ANY static host,
 * so the server that proves it is the smallest one that can serve a directory. The UI test tier
 * serves its own bundle through it too (scripts/serve-ui-bundle.mjs).
 *
 * The build's base path is read from the built index.html (the first module script src, e.g.
 * `/demo/assets/index-*.js` or `/kangentic/assets/...`), so the tree is mounted wherever the
 * build expects to live and a Pages-style base can be smoke-tested locally.
 *
 *   import { startDemoServer } from './static-server.mjs';
 *   const server = await startDemoServer({ distDir: 'dist/demo' });
 *   server.url  // http://127.0.0.1:<port>/demo/
 *   await server.close();
 */
import http from 'node:http';
import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';

const MIME_TYPES = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.mjs': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.json': 'application/json; charset=utf-8',
  '.svg': 'image/svg+xml',
  '.png': 'image/png',
  '.jpg': 'image/jpeg',
  '.gif': 'image/gif',
  '.webp': 'image/webp',
  '.ico': 'image/x-icon',
  '.woff': 'font/woff',
  '.woff2': 'font/woff2',
  '.ttf': 'font/ttf',
  '.wasm': 'application/wasm',
  '.wav': 'audio/wav',
  '.map': 'application/json',
  '.txt': 'text/plain; charset=utf-8',
};

/** What the site's host packs before it sends it. The others are packed already. */
const PACKED_TYPES = new Set(['.html', '.js', '.mjs', '.css', '.json', '.svg', '.wasm', '.map', '.txt', '.ttf']);

/**
 * Sends `body` as a line of that speed does: a piece at a time, and all answers share the line. A timer wakes late, on
 * Windows by up to 16 ms. So the next piece is reckoned from when the last one was due, and not from when it went.
 *
 * @param {{ megabitsPerSecond: number; latencyMs: number }} line
 */
export function slowLine({ megabitsPerSecond, latencyMs }) {
  const bytesPerMs = (megabitsPerSecond * 1e6) / 8 / 1000;
  const pieceBytes = Math.max(1024, Math.round(bytesPerMs * 20));
  let freeAt = 0;
  let answers = 0;
  const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
  return async (response, body) => {
    await wait(latencyMs);
    // Nothing was on the line until now.
    if (answers === 0) freeAt = Math.max(freeAt, performance.now());
    answers += 1;
    for (let offset = 0; offset < body.length && !response.destroyed; offset += pieceBytes) {
      const piece = body.subarray(offset, offset + pieceBytes);
      freeAt += piece.length / bytesPerMs;
      const early = freeAt - performance.now();
      if (early > 0) await wait(early);
      response.write(piece);
    }
    answers -= 1;
    response.end();
  };
}

/** Reads the base path the build was made for out of its index.html. */
export function readBuildBase(distDir) {
  const indexPath = path.join(distDir, 'index.html');
  if (!fs.existsSync(indexPath)) {
    throw new Error(`No web build at ${indexPath}. Run "npm run build:demo" first.`);
  }
  const html = fs.readFileSync(indexPath, 'utf8');
  // `*`, not `+`: a build made for the root serves `/assets/...`, with nothing before it. The UI
  // tier's bundle (scripts/build-ui-bundle.mjs) is one, and reads here as the base `/`.
  const match = html.match(/<script[^>]+type="module"[^>]+src="([^"]*)\/assets\//);
  if (!match) throw new Error(`Could not find the module script in ${indexPath}; is this a web build?`);
  return `${match[1]}/`;
}

/**
 * @param {object} options
 * @param {string} options.distDir The web build to serve, e.g. `dist/demo`.
 * @param {number} [options.port] 0, the default, binds an ephemeral port.
 * @param {string} [options.host]
 * @param {Record<string, { body: string; contentType?: string }>} [options.extraRoutes]
 * @param {{ megabitsPerSecond?: number; latencyMs?: number }} [options.asHost] Sends the files as the site's host does:
 *   packed with gzip, a .wasm file too, and kept by the browser for ten minutes. With a speed, as slowly as such a line.
 */
export function startDemoServer({ distDir, port = 0, host = '127.0.0.1', extraRoutes = {}, asHost }) {
  /** @type {Map<string, Buffer>} */
  const packed = new Map();
  /** What was sent since the caller last emptied it: each file with the bytes it took on the line. */
  const sent = [];
  const sendSlowly = asHost?.megabitsPerSecond
    ? slowLine({ megabitsPerSecond: asHost.megabitsPerSecond, latencyMs: asHost.latencyMs ?? 0 })
    : null;
  const sendAsHost = (response, filePath, extension) => {
    const isPacked = PACKED_TYPES.has(extension);
    if (!packed.has(filePath)) {
      const file = fs.readFileSync(filePath);
      packed.set(filePath, isPacked ? zlib.gzipSync(file, { level: 9 }) : file);
    }
    const body = packed.get(filePath);
    sent.push({ file: path.relative(path.resolve(distDir), filePath).split(path.sep).join('/'), bytes: body.length });
    response.writeHead(200, {
      'content-type': MIME_TYPES[extension] ?? 'application/octet-stream',
      'content-length': body.length,
      'cache-control': 'max-age=600',
      ...(isPacked ? { 'content-encoding': 'gzip' } : {}),
    });
    if (sendSlowly) void sendSlowly(response, body);
    else response.end(body);
  };
  const absoluteDist = path.resolve(distDir);
  const base = readBuildBase(absoluteDist);
  const server = http.createServer((request, response) => {
    const requestUrl = new URL(request.url ?? '/', 'http://localhost');
    let pathname = decodeURIComponent(requestUrl.pathname);
    if (extraRoutes[pathname]) {
      const extra = extraRoutes[pathname];
      response.writeHead(200, { 'content-type': extra.contentType ?? 'text/html; charset=utf-8', 'cache-control': 'no-store' });
      response.end(extra.body);
      return;
    }
    if (!pathname.startsWith(base)) {
      response.writeHead(404, { 'content-type': 'text/plain' });
      response.end(`Not found: the build is mounted at ${base}`);
      return;
    }
    pathname = pathname.slice(base.length);
    if (pathname === '' || pathname.endsWith('/')) pathname += 'index.html';
    const filePath = path.join(absoluteDist, pathname);
    if (!filePath.startsWith(absoluteDist) || !fs.existsSync(filePath) || fs.statSync(filePath).isDirectory()) {
      response.writeHead(404, { 'content-type': 'text/plain' });
      response.end('Not found');
      return;
    }
    const extension = path.extname(filePath).toLowerCase();
    if (asHost) {
      sendAsHost(response, filePath, extension);
      return;
    }
    response.writeHead(200, {
      'content-type': MIME_TYPES[extension] ?? 'application/octet-stream',
      'content-length': fs.statSync(filePath).size,
      'cache-control': 'no-store',
    });
    fs.createReadStream(filePath).pipe(response);
  });
  return new Promise((resolve, reject) => {
    server.on('error', reject);
    server.listen(port, host, () => {
      const address = server.address();
      const boundPort = typeof address === 'object' && address ? address.port : port;
      resolve({
        base,
        port: boundPort,
        origin: `http://${host}:${boundPort}`,
        url: `http://${host}:${boundPort}${base}`,
        /** Extra routes can be added after start: `server.routes['/bench.html'] = { body }`. */
        routes: extraRoutes,
        /** With `asHost`: what went out, in order. Set its length to 0 to begin again. */
        sent,
        close: () => new Promise((done) => server.close(() => done())),
      });
    });
  });
}
