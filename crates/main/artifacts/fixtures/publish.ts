/** Boards read as they are drawn and made flat, and the files and calls of a Publish. */
import * as drawnBoards from '../../../../src/main/artifacts/local/drawn-boards';
import { flatBoard } from '../../../../src/main/artifacts/local/flat-board';
import { buildPublish } from '../../../../src/main/artifacts/local/publish-build';
import { isPublishedPageLink } from '../../../../src/main/artifacts/local/artifact-publish';
import { LocalArtifactStore } from '../../../../src/main/artifacts/local/local-artifact-store';
import type { FlatBoard, PublishCallsInput, PublishFile } from '../../../../src/main/agent/shared/artifact-publishing';
import type { LocalArtifact, LocalArtifactPublished, LocalArtifactPublishedForm } from '../../../../src/shared/types';
import { MemoryFs, ROOT } from './memory';

type DrawnBoard = drawnBoards.DrawnBoard;
type Files = Record<string, string>;

const NONCE = 'abc123';
const SERVED = 'http://127.0.0.1:4000/a/token/v1.rabc';

const drawn = (overrides: Partial<DrawnBoard> = {}): DrawnBoard => ({
  rootAttributes: [], bodyAttributes: [], rootFontSize: '16px', bodyBackground: null, plainWhite: true,
  styles: [], html: '<p>Board</p>', references: [], inlineStyles: [], scripts: [], needsItsPage: false, ...overrides,
});
const sheet = (css: string, media = ''): Partial<DrawnBoard> => ({ styles: [{ css, href: null, media }] });
const linked = (href: string, media = ''): Partial<DrawnBoard> => ({ styles: [{ css: null, href, media }] });
const scripted = (source: string | null, text = ''): Partial<DrawnBoard> => ({ scripts: [{ source, text }] });
const token = (index: number | string, kind = 'reference', nonce = NONCE): string => `kng${kind}${nonce}n${index}e`;
const referenced = (...references: string[]): Partial<DrawnBoard> => ({ references, html: references.map((_, index) => `<img src="${token(index)}">`).join('') });

const textFiles = (files: PublishFile[]): [string, string][] => files.map((file) => [file.path, file.bytes.toString('latin1')]);
const shownBoard = (board: FlatBoard | null): unknown => board && { ...board, files: textFiles(board.files) };

async function flattened(overrides: Partial<DrawnBoard> | null, files: Files): Promise<unknown> {
  const reads: string[] = [];
  const board = await flatBoard({
    title: 'Cart', width: 800, nonce: NONCE,
    read: { address: `${SERVED}/boards/1.html`, height: 480, board: overrides && drawn(overrides) },
    readFile: async (file) => { reads.push(file); return file in files ? Buffer.from(files[file]) : null; },
  });
  return { board: shownBoard(board), reads };
}

const MORE = { 'boards/more.css': 'h2{color:red}' };
const PICTURE = { 'pictures/a.png': 'picture' };
const FLAT: [Partial<DrawnBoard> | null, Files][] = [
  [null, {}], [{ needsItsPage: true }, {}], [{}, {}],
  ...['a{background:image-set("a.png" 1x)}', 'a{background:IMAGE-SET( \'a.png\' 1x)}', 'a{background:image-set(url(none.png) 1x)}', '@import "more.css" layer(base);', '@import "more.css" layer;', '@import url(more.css) supports(display:grid);',
    '@import "more.css" players;', '@import "more.css" screen and (min-width:600px);', '@import "more.css";a{}', '@import url(data:text/css,h1%7B%7D);@import "data:text/css;base64,cHt9" print;', '@import "none.css";p{}', '@import "http://example.invalid/more.css";p{',
    'a{background:url(data:text/plain,hello)}', 'a{background:url(data:image/png;base64,AAAA)}', 'a{background:url(data:image/png;base64,)}', 'a{background:url(data:image/png)}', 'a{background:url(data:,)}', 'a{background:url(data:,x)}',
    'a{background:url("DATA:Image/SVG+XML ; charset=utf-8,%3csvg id=\u00e9%zz%2%41#part")}', 'a{src:url(data:application/font-woff2;charset=utf-8;BASE64,d29m_-Mg%3D%3D)}', 'a{background:url(#local) , url( "" )}', '@charset "utf-8";/* gone */a{b:"/*x*/"}', '',
  ].map((css): [Partial<DrawnBoard>, Files] => [sheet(css), MORE]),
  ...['font/ttf', 'application/x-font-truetype', 'font/otf', 'application/x-font-opentype', 'image/jpg', 'image/avif', 'image/bmp', 'application/x-font-woff'].map((type): [Partial<DrawnBoard>, Files] => [referenced(`data:${type},x`), {}]),
  [{ inlineStyles: ['background:image-set("a.png" 1x)'] }, {}], [{ bodyBackground: 'image-set("a.png" 1x)' }, {}], [{ inlineStyles: ['background:url(data:application/octet-stream;base64,AAAA)'] }, {}],
  ...['data:text/javascript,1', ' DATA:text/javascript,1', 'blob:http://127.0.0.1:4000/id', 'http://example.invalid/app.js', '/a/token/v1.rabc/app.js', '../app.js?x#y', '', 'gone.js'].map((source): [Partial<DrawnBoard>, Files] => [scripted(source), { 'app.js': 'button.addEventListener("click", open)', 'boards/1.html': 'x' }]),
  [scripted('app.js'), { 'boards/app.js': 'document.body.append("Hello")' }],
  ...['', ' ', 'x.onclick = go', 'x.onclick == go', 'x.on = go', 'new ResizeObserver (f)', 'x.animate ({})', 'important()', 'import(x)', 'setTimeout', 'document.title = 1', 'kngBoardHeight'].map((text): [Partial<DrawnBoard>, Files] => [scripted(null, text), {}]),
  [linked('a.css'), { 'boards/a.css': '@import "a.css"; p{color:red}' }], [linked('a.css', ' print '), { 'boards/a.css': '\ufeff@import url("../b c.css");' , 'b c.css': 'q{background:url(pictures/a.png)}', ...PICTURE }], [linked('', 'ALL'), {}], [linked('data:text/css,p%7Bcolor:red'), {}],
  [{ ...referenced('../pictures/a.png', '../pictures/a.png#x', ' ../pictures/a.png?v=1 '), ...sheet('a{background:url(../pictures/a.png)}'), inlineStyles: ['background:url(../pictures/a.png)'] }, PICTURE],
  [referenced('../missing.png', 'http://example.invalid/a.png', '/a/token/v2/a.png', '/a/token/v1.rabc/%ZZ.png', 'http://[bad', '#part', ' ', '../../../../a.png', '/a/token/v1.rabc/x.PNG#a"b'), { 'x.PNG': 'x' }],
  [{ references: [`#${token(1)}`, '#second'], html: `<a href="${token(0)}">one</a><a href="${token(1)}">two</a>` }, {}],
  [{ references: ['#first'], inlineStyles: ['a:"<&>"'], html: [token(0), token(5), token('99999999999999999999999'), token(0, 'reference', 'other9'), token(0, 'style'), token('00'), token(1, 'style')].join(' ') }, {}],
  [{ styles: [...sheet('a{background:url(../pictures/a.png)}').styles ?? [], ...sheet('b{background:url(data:image/gif,b) , url(../pictures/a.png)}').styles ?? []], rootAttributes: [['STYLE', 'c:url(data:image/gif,c)'], ['lang', 'en']], bodyAttributes: [['class', '"dark"'], ['style', '']] }, PICTURE],
  [{ rootAttributes: [['lang', 'en'], ['style', 'color:red']], bodyAttributes: [['class', 'dark']], rootFontSize: '18px', bodyBackground: 'url(../pictures/bg.png) no-repeat', plainWhite: false,
    styles: [{ css: null, href: 'page.css', media: 'screen' }, { css: 'p{margin:0}', href: null, media: 'all' }, { css: '   ', href: null, media: '' }, { css: null, href: null, media: '' }],
    html: `<img src="${token(0)}"><p style="${token(0, 'style')}">Hi</p>`, references: ['../pictures/logo.png'], inlineStyles: ['background:url(../pictures/bg.png)'],
  }, {
    'boards/page.css': '@charset "utf-8"; @import "more.css" print; body{margin:0} .logo{background:url(../pictures/logo.png)}', 'boards/more.css': 'h2{letter-spacing:2px}', 'pictures/logo.png': 'logo', 'pictures/bg.png': 'background',
  }],
  [sheet('@keyframes spin{to{transform:rotate(360deg)}} .spinner{animation:spin 1s linear infinite}'), {}],
];

const whole = drawn({ rootAttributes: [['a', 'b']], styles: [{ css: 'x', href: null, media: '' }], scripts: [{ source: null, text: '' }] }) as unknown as Record<string, unknown>;
const lacking = (record: Record<string, unknown>, key: string): unknown => Object.fromEntries(Object.entries(record).filter(([name]) => name !== key));
const SHAPES: unknown[] = [
  null, 'x', 5, [], {}, whole, { ...whole, more: 1 }, { ...whole, bodyBackground: 'red' },
  ...Object.keys(whole).flatMap((key) => [lacking(whole, key), { ...whole, [key]: null }, { ...whole, [key]: 7 }, { ...whole, [key]: [7] }, { ...whole, [key]: [] }]),
  ...['16', '16px ', '16.5px', '.5px', '1e3px', '\u0661px', '16px\n'].map((rootFontSize) => ({ ...whole, rootFontSize })),
  ...[['a'], ['a', 'b', 'c'], ['a', 5], 'ab', { 0: 'a', 1: 'b' }].map((pair) => ({ ...whole, rootAttributes: [pair] })),
  ...[{ css: 'x', href: null }, { css: 'x', media: '' }, { css: 5, href: null, media: '' }, ['x', null, ''], { css: null, href: 'x', media: null }].map((style) => ({ ...whole, styles: [style] })),
  ...[{ source: null }, { text: '' }, { source: 5, text: '' }, [null, ''], { source: 'x', text: 'y', more: 1 }].map((script) => ({ ...whole, scripts: [script] })),
];

const TASK = 'e6c16486-2e84-4348-85f6-a36480245a20';
const ARTIFACT = 'art000000001';
const VERSION = `${ROOT}/${TASK}/${ARTIFACT}/v2`;
const PAGE = 'https://claude.ai/artifact/Canvas1';

interface Shown { height: number; board: DrawnBoard | null }
interface Try {
  files: Files;
  kind: 'page' | 'canvas';
  boards?: Shown[] | null;
  original?: LocalArtifact['original'];
  published?: Partial<LocalArtifactPublished>;
  unfinished?: { url: string; form: LocalArtifactPublishedForm; files: string[] };
  hasCanvas?: boolean;
  limit?: number;
}

async function published(input: Try): Promise<unknown> {
  const fs = new MemoryFs();
  for (const [file, text] of Object.entries(input.files)) fs.files.set(`${VERSION}/${file}`, Buffer.from(text));
  const drawings = new MemoryFs();
  drawings.files.set(`${ROOT}/${TASK}-publish/${ARTIFACT}-v1/old.html`, Buffer.from('old'));
  drawings.files.set(`${ROOT}/${TASK}/draft.html`, Buffer.from('draft'));
  const asked: unknown[] = [];
  const artifact: LocalArtifact = {
    id: ARTIFACT, taskId: TASK, name: 'Checkout & "co"', kind: input.kind, original: input.original ?? null, nextVersion: 3, createdAt: '2026-01-01T00:00:00.000Z', updatedAt: '2026-01-01T00:00:00.000Z',
    versions: [{ number: 1, savedAt: '', bytes: 1 }, { number: 2, savedAt: '2026-01-01T00:00:00.000Z', bytes: 1 }],
    ...(input.published ? { published: { url: PAGE, version: 1, publishedAt: '2026-01-01T00:00:00.000Z', ...input.published } } : {}),
  };
  const outcome = async (): Promise<unknown> => {
    try {
      const { calls: _calls, ...built } = await buildPublish({
        artifact, version: 2, store: new LocalArtifactStore(fs), drawings, unfinished: input.unfinished ?? null,
        publishing: {
          tool: 'Artifact', limits: { fileBytes: input.limit ?? 1000000 },
          ...(input.hasCanvas === false ? {} : {
            canvasFiles: (title: string, boards: FlatBoard[]) => (boards.some((board) => board.height > 8000) ? null
              : [{ path: 'project/canvas.json', bytes: Buffer.from([title, ...boards.map((board) => board.title)].join('|')) }, ...boards.map((board, index) => ({ path: `project/${index}.html`, bytes: Buffer.from(board.html) }))]),
          }),
          calls: (call: PublishCallsInput) => { asked.push(['calls', call]); return { lines: [], resultsToUpdate: 1, resultsToCreate: 2 }; },
        } as never,
        viewerUrl: async () => (query) => { asked.push(['query', Object.entries(query)]); return 'http://127.0.0.1:4000/viewer/index.html'; },
        read: async () => (input.boards === null ? null : (input.boards ?? []).map(({ height, board }, index) => ({ address: `${SERVED}/boards/${index + 1}.html`, height, board }))),
      });
      return built;
    } catch (error) {
      return { refused: (error as Error).message };
    }
  };
  return { outcome: await outcome(), asked, drawings: drawings.tree() };
}

const canvas = (...titles: string[]): Files => ({
  'canvas.json': JSON.stringify({ boards: titles.map((title, index) => ({ file: `boards/${index + 1}.html`, title, width: 800 })) }),
  ...Object.fromEntries(titles.map((title, index) => [`boards/${index + 1}.html`, `<body><p>${title}</p></body>`])),
});
const TWO = canvas('Cart', 'Pay & go');
const board = (overrides: Partial<DrawnBoard> = {}, height = 600): Shown => ({ height, board: drawn(overrides) });
const KEPT: Shown = { height: 450.5, board: null };
const NAMED = `<img src="${token(0, 'reference', '0000000000000001')}">`;
const TRIES: Try[] = [
  { kind: 'canvas', files: { ...TWO, 'pictures/a.png': 'a' }, boards: [board({ html: NAMED, references: ['../pictures/a.png'] }), board()] },
  { kind: 'canvas', files: { ...TWO, 'pictures/a.png': 'a' }, boards: [board(), KEPT] },
  { kind: 'canvas', files: TWO, boards: [KEPT, board(scripted(null, 'setInterval(x)'))] },
  { kind: 'canvas', files: TWO, boards: [board(), board({}, 8001)] },
  { kind: 'canvas', files: TWO, boards: [board(), board()], hasCanvas: false },
  { kind: 'canvas', files: TWO, boards: null },
  { kind: 'canvas', files: { 'boards/1.html': 'x' }, boards: [board()] },
  { kind: 'canvas', files: { 'canvas.json': '{"boards":[]}' }, boards: [] },
  { kind: 'page', files: { 'index.html': '<h1>Pricing</h1>', 'img/logo.svg': '<svg/>' } },
  { kind: 'page', files: { 'index.html': '<p>', 'demo.mp4': 'x'.repeat(2_097_153) }, limit: 2_097_152 },
  { kind: 'page', files: { 'index.html': '<p>', 'demo.mp4': 'x'.repeat(2_097_152) }, limit: 2_097_152 },
  { kind: 'canvas', files: TWO, boards: [board(), board()], published: { form: 'canvas', files: ['project/canvas.json', 'project/0.html', 'project/9.html'] } },
  { kind: 'canvas', files: TWO, boards: [board(), board()], published: { form: 'page', files: ['index.html', 'boards/gone.html'] } },
  { kind: 'canvas', files: TWO, boards: [board(), board()], published: {} },
  { kind: 'canvas', files: TWO, boards: [board(), KEPT], published: { form: 'canvas' } },
  { kind: 'canvas', files: TWO, boards: [board(), board()], unfinished: { url: `${PAGE}x`, form: 'canvas', files: ['project/canvas.json', 'project/9.html'] } },
  { kind: 'canvas', files: TWO, boards: [board(), board()], unfinished: { url: `${PAGE}x`, form: 'page', files: ['index.html'] } },
  { kind: 'canvas', files: TWO, boards: [board(), board()], published: {}, unfinished: { url: `${PAGE}x`, form: 'page', files: ['index.html'] } },
  { kind: 'canvas', files: TWO, boards: [board(), KEPT], published: { form: 'canvas' }, unfinished: { url: `${PAGE}x`, form: 'page', files: ['gone.html'] } },
  { kind: 'page', files: { 'index.html': 'x' }, published: { form: 'page' } },
  // The page the Original came from is somebody's own, and is not written over.
  { kind: 'page', files: { 'index.html': 'x' }, original: { kind: 'claude', url: `${PAGE}Original`, file: 'page.html', bytes: 1, savedAt: '2026-01-01T00:00:00.000Z' } },
];

const LINKS = [
  'https://claude.ai/public/artifacts/0000aaaa-1111-2222-3333-444455556666', 'HTTPS://claude.ai/artifact/x', PAGE, 'http://claude.ai/artifact/x', 'claude.ai/artifact/x', 'ftp://claude.ai/artifact/x', 'https://github.com/a/b/issues/1', 'https://linear.app/a/issue/X-1',
  'https://www.figma.com/design/abc/X', 'https://example.com/x', 'https://gist.github.com/a/b', 'https://docs.google.com/document/d/abc/edit', 'https://a.atlassian.net/browse/X-1', '', 'https://',
];

/** The pages hold the script of a board, which is newer than 0.74.0. */
export const publishBuilds = {
  'publish-builds': { platform: 'linux', now: '2026-01-02T03:04:05.678Z', call: published, inputs: TRIES.map((input) => [input]) },
};

export const publish = {
  'board-scripts': { call: () => [drawnBoards.readBoardScript(NONCE), drawnBoards.READ_FRAMES_SCRIPT], inputs: [[]] },
  'drawn-shapes': { call: (value: unknown) => drawnBoards.isDrawnBoard(value), inputs: SHAPES.map((value) => [value]) },
  'flat-boards': { call: flattened, inputs: FLAT },
  'published-links': { call: isPublishedPageLink, inputs: LINKS.map((link) => [link]) },
};
