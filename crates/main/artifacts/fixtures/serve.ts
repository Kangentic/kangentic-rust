/** The artifact server, run without a network: each request is an object, and so is its answer. */
import { createHash } from 'node:crypto';
import * as serverModule from '../../../../src/main/artifacts/local/artifact-server';
import {
  artifactFileCsp, artifactPdfCsp, contentTypeOf, entityTagOf, isAllowedHost, parseArtifactRequestPath, requestedRange,
  STREAM_THRESHOLD_BYTES, type ArtifactServer,
} from '../../../../src/main/artifacts/local/artifact-server';
import { stackedPage } from '../../../../src/main/artifacts/local/stacked-page';

type Version = number | 'original';
/** A text, a number of digits, or a file that says it is larger than it is: `[size, held]`. */
type Held = string | number | [size: number, held: number];
interface Shown {
  files: Record<string, Held>;
  opens?: boolean;
  modified?: number;
  lists?: [path: string, size: number, hash: string | null][] | null;
}
type Step =
  | ['show', key: string, shown: Shown]
  | ['hide', key: string]
  | ['forget', key: string, version: number]
  | ['get', target: string, head?: Record<string, string>];

const digits = (length: number): Buffer => {
  const bytes = Buffer.alloc(length);
  for (let index = 0; index < length; index += 1) bytes[index] = 48 + (index % 10);
  return bytes;
};
const bytesOf = (held: Held): Buffer => (typeof held === 'string' ? Buffer.from(held) : digits(typeof held === 'number' ? held : held[1]));

const PORT = 5000;

async function playSteps(steps: Step[]): Promise<unknown> {
  const reports: unknown[] = [];
  const reporter = (serverModule as unknown as { artifactServerReporter: { report: (error: Error, options: { tags: unknown }) => boolean } }).artifactServerReporter;
  reporter.report = (_error, options) => { reports.push(options.tags); return true; };
  const Server = serverModule.ArtifactServer as unknown as new (http: unknown, port: number, options: unknown) => ArtifactServer;
  const server = new Server({}, PORT, { viewerRoot: () => '/app/viewer' });
  const handle = (server as unknown as { handle: (request: unknown, response: unknown) => Promise<void> }).handle.bind(server);
  const tokens: string[] = [];
  const answers: unknown[] = [];
  let asked: string[] = [];

  const show = (key: string, { files, opens, modified, lists }: Shown): void => {
    const name = (version: Version, file: string): string => `${version}/${file}`;
    const token = server.register(
      key,
      async (version, file) => {
        asked.push(`read ${name(version, file)}`);
        const held = files[name(version, file)];
        if (held === 'broken') throw new Error('the disk failed');
        return held === undefined ? null : bytesOf(held);
      },
      opens ? async (version, file) => {
        asked.push(`open ${name(version, file)}`);
        const held = files[name(version, file)];
        if (held === undefined) return null;
        const bytes = bytesOf(held);
        return {
          size: Array.isArray(held) ? held[0] : bytes.length,
          modifiedMs: modified ?? null,
          read: async (start: number, length: number) => {
            asked.push(`span ${start} ${length}`);
            return bytes.subarray(start, start + length);
          },
          close: async () => undefined,
        };
      } : null,
      lists === undefined ? null : async (version) => {
        asked.push(`list ${version}`);
        return lists?.map(([path, size, hash]) => ({ path, size, hash })) ?? null;
      },
    );
    if (!tokens.includes(token)) tokens.push(token);
  };

  const get = async (target: string, { method = 'GET', ...headers }: Record<string, string> = {}): Promise<unknown> => {
    const sent: Buffer[] = [];
    const set = new Map<string, string>();
    let isBroken = false;
    const response = {
      statusCode: 0,
      headersSent: false,
      destroyed: false,
      setHeader: (name: string, value: string) => void set.set(name.toLowerCase(), value),
      once: () => undefined,
      off: () => undefined,
      write: (piece: Buffer) => { response.headersSent = true; sent.push(piece); return true; },
      end: (last?: Buffer) => { if (last) sent.push(last); },
      destroy: () => { isBroken = true; },
    };
    const url = target.replace(/\$(\d)/g, (_all, index: string) => tokens[Number(index)]);
    try {
      await handle({ url, method, headers: { host: `127.0.0.1:${PORT}`, ...headers } }, response);
    } catch {
      // The listener around `handle` reports it, without its message, and sends an empty 500 with what is set already.
      // The port leaves out what is said of the file by then, its length above all, because none of the file follows.
      const kept = ['access-control-allow-origin', 'referrer-policy', 'x-content-type-options'];
      return { threw: true, headers: Object.fromEntries([...set].filter(([name]) => kept.includes(name)).sort(([left], [right]) => (left < right ? -1 : 1))) };
    }
    const body = Buffer.concat(sent);
    return {
      status: response.statusCode,
      headers: Object.fromEntries([...set].sort(([left], [right]) => (left < right ? -1 : 1))),
      body: body.length < 400 ? body.toString('utf8') : `${body.length} ${createHash('sha256').update(body).digest('hex')}`,
      isBroken,
    };
  };

  for (const step of steps) {
    asked = [];
    let answer: unknown = null;
    switch (step[0]) {
      case 'show': show(step[1], step[2]); break;
      case 'hide': server.unregister(step[1]); break;
      case 'forget': server.forgetVersion(step[1], step[2]); break;
      case 'get': answer = await get(step[1], step[2]); break;
    }
    answers.push({ answer, asked });
  }
  return { answers, tokens, reports };
}

const TOKEN = 'a'.repeat(48);
const LARGE = STREAM_THRESHOLD_BYTES + 1234;
const TWO: Record<string, Held> = { '2/index.html': '<body><p>v2</p></body>', 'original/index.html': '<p>original</p>', 'original/clip.mp4': '0123456789', '2/doc.PDF': '%PDF', '2/a b/é.css': 'p{}', '2/noext': 'x' };
const sixteen = 16 * 1024 * 1024;

const SERVE_STEPS: Step[][] = [
  [
    ['show', 'k', { files: TWO }],
    ['get', '/a/$0/v2/index.html'], ['get', '/a/$0/v2.rabc/index.html'], ['get', '/a/$0/original/index.html'], ['get', '/a/$0/original/index.html', { method: 'HEAD' }],
    ['get', '/a/$0/v2/doc.PDF'], ['get', '/a/$0/v2/a%20b/%C3%A9.css'], ['get', '/a/$0/v2/noext'], ['get', '/a/$0/v2/gone.html'], ['get', '/a/$0/v2/gone.html'],
    ['get', `/a/${TOKEN}/v2/index.html`], ['get', `/d/${TOKEN}/v2`], ['get', '/d/$0/v2'], ['get', '/elsewhere'], ['get', '/a/$0/v2/..%2Fx'],
    ['get', '/a/$0/v2/index.html', { host: 'evil.example' }], ['get', '/a/$0/v2/index.html', { host: '' }], ['get', '/a/$0/v2/index.html', { host: 'localhost:5000' }],
    ['get', '/a/$0/v2/index.html', { method: 'POST' }], ['get', '/a/$0/v2/index.html', { method: 'OPTIONS' }],
  ],
  [
    ['show', 'k', { files: TWO }],
    ...['bytes=2-5', 'bytes=10-', 'bytes=-3', 'bytes=-0', 'items=1-2', ''].flatMap((range): Step[] => [['get', '/a/$0/original/clip.mp4', { range }], ['get', '/a/$0/original/clip.mp4', { range, method: 'HEAD' }]]),
    ['get', '/a/$0/original/index.html', { range: 'bytes=0-1' }],
  ],
  [
    ['get', '/viewer/'], ['get', '/viewer/index.html?a=1'], ['get', '/viewer/index.html', { method: 'HEAD' }], ['get', '/viewer'], ['get', '/viewer/viewer.js'], ['get', '/viewer/viewer.css'],
    ['get', '/viewer/favicon.ico'], ['get', '/viewer/..%2Foutside.txt'], ['get', '/viewer/folder'], ['get', '/viewer/%zz'], ['get', '/viewer/folder/x.json'],
  ],
  [
    ['show', 'k', { files: { '1/broken.css': 'broken', '1/a.css': 'a' } }], ['get', '/a/$0/v1/broken.css'], ['get', '/a/$0/v1/a.css'], ['get', '/a/$0/v1/a.css'],
    ['show', 'k', { files: { '1/a.css': 'b' } }], ['get', '/a/$0/v1/a.css'], ['forget', 'k', 2], ['get', '/a/$0/v1/a.css'], ['forget', 'k', 1], ['get', '/a/$0/v1/a.css'],
    ['forget', 'other', 1], ['hide', 'other'], ['hide', 'k'], ['get', '/a/$0/v1/a.css'], ['show', 'k', { files: { '1/a.css': 'c' } }], ['get', '/a/$0/v1/a.css'], ['get', '/a/$1/v1/a.css'],
  ],
  [
    ['show', 'k', { files: { '4/canvas.json': '{}', '4/board.html': '<p>board</p>', '4/kit/styles.css': 'p{}' }, lists: [['canvas.json', 2, null], ['board.html', 12, null], ['kit/styles.css', 3, null]] }],
    ['get', '/d/$0/v4.rabc'], ['get', '/d/$0/v4'], ['get', '/d/$0/v4', { method: 'HEAD' }], ['get', '/a/$0/v4/board.html'], ['get', '/d/$0/original'], ['get', '/d/$0/v4/board.html'],
    ['forget', 'k', 4], ['get', '/d/$0/v4'],
    ['show', 'k', { files: { '4/a.css': 'a' }, lists: [['a.css', 1, null], ['gone.css', 1, null], ['large.mp4', LARGE, null], ['10', 1, 'f'.repeat(64)], ['known.mp4', LARGE, 'b'.repeat(64)]] }],
    ['forget', 'k', 4], ['get', '/d/$0/v4'], ['get', '/d/$0/v4'],
    ['show', 'k', { files: {}, lists: null }], ['get', '/d/$0/v5'],
    ['show', 'k', { files: {}, lists: [] }], ['get', '/d/$0/v5'],
    ['show', 'k', { files: {}, lists: Array.from({ length: 401 }, (_, index) => [`f${index}`, 1, 'a'.repeat(64)]) }], ['get', '/d/$0/v6'],
  ],
  [
    ['show', 'k', { opens: true, files: { '1/clip.mp4': LARGE, '1/short.mp4': [LARGE, 1000], '1/gone.mp4': [LARGE, 0] }, lists: [['clip.mp4', LARGE, null], ['short.mp4', LARGE, null], ['missing.mp4', LARGE, null]] }],
    ['get', '/d/$0/v1'], ['get', '/a/$0/v1/clip.mp4'], ['get', '/a/$0/v1/clip.mp4', { method: 'HEAD' }], ['get', '/a/$0/v1/clip.mp4', { range: 'bytes=1048570-3145730' }], ['get', '/a/$0/v1/clip.mp4', { range: `bytes=${LARGE}-` }],
    ['get', '/a/$0/v1/short.mp4'], ['get', '/a/$0/v1/gone.mp4'], ['get', '/a/$0/v1/missing.mp4'],
  ],
  [
    ['show', 'k', { opens: true, modified: 1_767_323_045_678.9, files: { 'original/run.log': LARGE, 'original/small.txt': 'small', 'original/empty.mp3': '', 'original/tiny.mp3': 'abc', '1/small.txt': 'small', '1/run.log': LARGE, 'original/page.html': '<p>x</p>' } }],
    ['get', '/a/$0/original/run.log'], ['get', '/a/$0/original/small.txt'], ['get', '/a/$0/original/small.txt', { 'if-none-match': '"5-19b7ca98f2e"' }], ['get', '/a/$0/original/small.txt', { 'if-none-match': '"old"' }],
    ['get', '/a/$0/original/tiny.mp3', { range: 'bytes=1-', 'if-range': '"old"' }], ['get', '/a/$0/original/tiny.mp3', { range: 'bytes=1-', 'if-range': '"3-19b7ca98f2e"' }], ['get', '/a/$0/original/tiny.mp3', { range: 'bytes=1-', 'if-range': '' }], ['get', '/a/$0/original/tiny.mp3', { range: 'bytes=9-' }],
    ['get', '/a/$0/original/empty.mp3'], ['get', '/a/$0/original/empty.mp3', { range: 'bytes=0-' }], ['get', '/a/$0/original/page.html'],
    ['get', '/a/$0/v1/small.txt', { 'if-none-match': '"5-19b7ca98f2e"' }], ['get', '/a/$0/v1/small.txt'], ['get', '/a/$0/v1/run.log', { 'if-range': '"x"', range: 'bytes=0-9' }], ['get', '/a/$0/v1/run.log', { range: 'bytes=0-9' }],
  ],
  [
    ['show', 'k', { files: { ...Object.fromEntries(Array.from({ length: 5 }, (_, index) => [`1/f${index}`, sixteen])), '1/over': sixteen + 1 } }],
    ['get', '/a/$0/v1/f0'], ['get', '/a/$0/v1/f1'], ['get', '/a/$0/v1/f2'], ['get', '/a/$0/v1/f3'], ['get', '/a/$0/v1/f0'], ['get', '/a/$0/v1/f4'], ['get', '/a/$0/v1/f0'], ['get', '/a/$0/v1/f1'], ['get', '/a/$0/v1/over'], ['get', '/a/$0/v1/over'],
  ],
];

const PATHS = [
  `/a/${TOKEN}/v3/boards/pricing.html`, `/a/${TOKEN}/original/index.html`, '/viewer/', '/viewer', '/viewer/viewer.js?x=1', '/viewer/a/b.js#x', `/a/${TOKEN}/v3.rmk2x9f0a/boards/pricing.html`, `/a/${TOKEN}/v3.r/index.html`, `/a/${TOKEN}/v3.rABC/index.html`, `/a/${TOKEN}/original.r1/index.html`,
  `/a/${TOKEN}/v1/../../secret`, `/a/${TOKEN}/v1/%2e%2e/secret`, `/a/${TOKEN}/v1/..%2Fsecret`, `/a/${TOKEN}/v1/a%5Cb`, `/a/${TOKEN}/v1/a%2Fb`, '/a/short/v1/index.html', `/a/${TOKEN.toUpperCase()}/v1/index.html`, `/a/${TOKEN}/v0/index.html`, `/a/${TOKEN}/latest/index.html`, `/a/${TOKEN}/v1/`, `/a/${TOKEN}/v1`, `/a/${TOKEN}/v1/a//b`,
  '/viewer/../index.html', '/viewer/%zz', '/mcp/project', '', '/', '//evil.example/viewer/x.js', 'http://evil.example/viewer/x.js', 'http://', `/d/${TOKEN}/v4`, `/d/${TOKEN}/v4.rabc`, `/d/${TOKEN}/original`, `/d/${TOKEN}/v4/x`, `/d/${TOKEN}`, '/d/short/v4', `\\a\\${TOKEN}\\v1\\x`, `/a/${TOKEN}/v1/caf%C3%A9 1.png`, `/a/${TOKEN}/v1/con.txt`,
];
const RANGES = ['bytes=0-', 'bytes=10-19', 'bytes=90-500', 'bytes=-10', 'bytes=-500', 'bytes=-0', 'bytes=100-', 'bytes=99-', 'bytes=20-10', 'bytes=0-1,5-6', 'items=0-1', 'bytes=-', 'bytes=a-b', ' bytes=0-1 ', 'bytes= 0-1', 'Bytes=0-1', 'bytes=99999999999999999999999-', 'bytes=0-99999999999999999999999', 'bytes=-99999999999999999999999', 'bytes=007-08', ''];

/** An answer with a board in it has the length of the board's script, which is newer than 0.74.0: `newer/` records these. */
export const serveSteps = {
  'serve-steps': {
    now: '2026-01-02T03:04:05.678Z', platform: 'linux', call: playSteps, inputs: SERVE_STEPS.map((steps) => [steps]),
    files: { '/app/viewer/index.html': '<!doctype html><p>viewer</p>', '/app/viewer/viewer.css': 'p{}', '/app/viewer/folder/x.json': '{}', '/app/outside.txt': 'outside' },
  },
};

export const serve = {
  'request-paths': { call: parseArtifactRequestPath, inputs: PATHS.map((path) => [path]) },
  'requested-range': { call: requestedRange, inputs: [[undefined, 100], ...RANGES.flatMap((range) => [[range, 100], [range, 0]])] },
  'allowed-host': { call: isAllowedHost, inputs: ['127.0.0.1:5000', 'localhost:5000', 'LOCALHOST:5000', 'evil.example:5000', '127.0.0.1:5001', '127.0.0.1', '', undefined].map((host) => [host, 5000]) },
  'content-types': {
    call: contentTypeOf,
    inputs: ['html', 'htm', 'css', 'js', 'mjs', 'json', 'svg', 'png', 'jpg', 'jpeg', 'gif', 'webp', 'avif', 'ico', 'pdf', 'woff', 'woff2', 'ttf', 'otf', 'txt', 'md', 'bmp', 'jxl', 'mp4', 'm4v', 'webm', 'mov', 'ogv', 'mp3', 'm4a', 'aac', 'wav', 'flac', 'ogg', 'oga', 'opus', 'zip', 'HTML'].map((extension) => [`a/b.c.${extension}`]).concat([['.html'], ['a.html/b'], ['a.']]),
  },
  'policies': { call: (origin: string) => [artifactFileCsp(origin), artifactPdfCsp(origin), serverModule.VIEWER_CSP], inputs: [['http://127.0.0.1:1234']] },
  'entity-tags': { call: entityTagOf, inputs: [[0, 0], [255, 1_767_323_045_678.9], [5, null], [1, -5.5]] },
  'viewer-url': {
    call: (query: Record<string, string>) => {
      const Server = serverModule.ArtifactServer as unknown as new (http: unknown, port: number, options: unknown) => ArtifactServer;
      return new Server({}, PORT, {}).viewerUrl(query);
    },
    inputs: [[{}], [{ a: 'x', keep: '1', board: 'a b/é&=+*-._~\'()!.html' }]],
  },
  'stacked-page': {
    call: stackedPage,
    inputs: [
      ['Plan <A> & "B"', []],
      ['é🎨', [{ file: 'a.html', title: 'A <b>', width: 1280, height: 720 }, { file: 'x y/b#1.html', title: '"q" \'s\'', width: 800.5, height: 600.2 }]],
    ],
  },
};
