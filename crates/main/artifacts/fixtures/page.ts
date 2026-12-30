/** Pages that are copied: what the serializer runs and writes, and what a link, a file or a canvas becomes. */
import * as serializer from '../../../../src/main/artifacts/local/page-serializer';
import * as originals from '../../../../src/main/artifacts/local/artifact-originals';
import * as canvas from '../../../../src/main/artifacts/local/claude-canvas-original';
import * as frame from '../../../../src/main/artifacts/local/claude-artifact-frame';
import * as shell from '../../../../src/main/artifacts/local/claude-shell-check';
import type { ArtifactFileInput } from '../../../../src/main/artifacts/local/local-artifact-store';

const hidden = { ...serializer, ...originals, ...canvas, ...frame, ...shell } as unknown as {
  LEAVE_OUT_EDITOR_SCRIPT: string;
  READ_LIST_SCRIPT: string;
  READ_MARKUP_SCRIPT: string;
  READ_FRAME_SCRIPT: string;
  PAGE_ANSWER_SCRIPT: string;
  FRAME_ADDRESSES_SCRIPT: string;
  HOLDS_ONLY_A_FRAME_SCRIPT: string;
  HOLDS_ANOTHER_FRAME_SCRIPT: string;
  serializePageScript: (cleanCopy: string) => string;
  fontRange: (text: string) => string;
  withoutUnusedFontSlices: (css: string, used: Set<string>) => string;
  importConditions: (condition: string) => string[];
  judgePage: (guest: unknown, link: URL) => Promise<string>;
  boardAddresses: (boards: canvas.ClaudeBoard[]) => Map<string, string>;
};

/** What a site answers for one address. `chunks` is a body in parts. */
interface Answer { status?: number; headers?: Record<string, string>; text?: string; chunks?: string[]; throws?: string }
type Site = Record<string, Answer>;
type Page = serializer.SerializedPage;

function sessionOf(site: Site, asked: string[]) {
  return {
    fetch: async (address: string): Promise<Response> => {
      asked.push(address);
      const answer = site[address] ?? { status: 404 };
      if (answer.throws) throw new Error(answer.throws);
      const parts = (answer.chunks ?? [answer.text ?? '']).map((part) => new Uint8Array(Buffer.from(part)));
      const body = new ReadableStream<Uint8Array>({
        start(controller) {
          for (const part of parts) controller.enqueue(part);
          controller.close();
        },
      });
      return new Response(body, { status: answer.status ?? 200, headers: answer.headers ?? {} });
    },
  } as unknown as Electron.Session;
}

async function copied(page: Page, site: Site): Promise<unknown> {
  const inlineAsked: string[] = [];
  const html = await serializer.inlineFiles(sessionOf(site, inlineAsked), structuredClone(page));
  const kitAsked: string[] = [];
  const kit = await serializer.kitFromPage(sessionOf(site, kitAsked), structuredClone(page));
  const assets = [...kit.assets].map(([name, bytes]) => [name, bytes.toString('utf8')]).sort(([left], [right]) => (left < right ? -1 : 1));
  return { html, asked: inlineAsked.sort(), kit: { sheets: kit.sheets, page: kit.page, fragments: kit.fragments, assets } };
}

const BASE = 'https://example.com/app/';
const pageOf = (html: string, more: Partial<Page> = {}): Page => ({
  html, images: [], styles: [], attributeStyles: [], base: BASE, loaded: null, fontRanges: [], title: 'Page', width: 1280, ...more,
});
const sheet = (css: string | null, more: Partial<serializer.SerializedStyle> = {}): serializer.SerializedStyle => ({ css, base: `${BASE}site.css`, conditions: [], root: 0, ...more });
const file = (text: string, type?: string): Answer => ({ text, headers: type === undefined ? {} : { 'content-type': type } });
const STYLED = '<head><style data-kng="0"></style></head>';
const box = (host: string): string => `<div data-kangentic-left-out="${host}" style="width:10px"></div>`;
const FONTS = 'https://fonts.test/v1/main.css';
const face = (name: string, range?: string): string => `@font-face { font-family: Sample; src: url(${name}.woff2) format('woff2');${range === undefined ? '' : ` unicode-range: ${range};`} }`;

const COPIES: [Page, Site][] = [
  [pageOf('<p>plain</p>'), {}],
  [pageOf('<img src="kng-image-0"><img src="kng-image-1"><img src="kng-image-2"><img src="kng-image-3"><img src="kng-image-9"><img src="kng-image-">', {
    images: ['file:///C:/Users/dev/secret.png', 'https://example.com/a.png', 'HTTPS://example.com/b', 'blob:https://example.com/1'],
  }), { 'https://example.com/a.png': file('pixels', 'image/webp; charset=binary'), 'HTTPS://example.com/b': file('more', 'image/png" onerror="alert(1)') }],
  [pageOf('<img src="kng-image-0"><img src="kng-image-1"><img src="kng-image-2"><img src="kng-image-3">', {
    images: ['https://example.com/gone.png', 'https://example.com/fails.png', 'https://example.com/parts.svg', 'https://example.com/huge.png'],
  }), {
    'https://example.com/fails.png': { throws: 'net::ERR_FAILED' },
    'https://example.com/parts.svg': { chunks: ['<svg', '/>'], headers: { 'content-type': 'IMAGE/SVG+XML', 'content-length': 'many' } },
    'https://example.com/huge.png': { text: 'x', headers: { 'content-length': '31457281' } },
  }],
  [pageOf(`${STYLED}<p style="kng-style-0">a</p><p style="kng-style-1">b</p><p style="kng-style-2">c</p>`, {
    styles: [
      sheet('.a:defined{background:url(img/a.png#part)} .b{background:url("../b.png")} :defined-not{} .c{content:":defined"} /* gone */'),
      sheet('.d{background:url(#local)}\n.e{background:url(data:image/gif;base64,AA)}', { conditions: ['@media print', '@layer x'] }),
      sheet('.f::after{content:"</style><b>"}'),
    ],
    attributeStyles: ['background: url("x.png") & "quoted"', 'background:url(missing.png)'],
  }), {
    'https://example.com/app/img/a.png': file('A', 'image/png'), 'https://example.com/b.png': file('B', 'image/jpeg'), 'https://example.com/app/x.png': file('X', 'font/woff2'),
  }],
  [pageOf(`${STYLED}<template><style data-kng="1"></style></template><style data-kng="01"></style><style data-kng="7"></style>`, {
    styles: [sheet('.a{background:url(a.png)}'), sheet('.b{background:url(a.png)}', { root: 1 }), sheet('.c{}\n\n\t\n}  .d{}')],
    loaded: ['https://example.com/app/a.png#x'], fragments: ['<b style="kng-style-0">x</b>', null, '<i></i>'], attributeStyles: ['background:url(b.png)'],
  }), { 'https://example.com/app/a.png': file('A', 'image/x-unknown'), 'https://example.com/app/b.png': file('B', 'image/png') }],
  [pageOf(`${STYLED}`, { styles: [sheet('.a{background:url(a.png)}.b{background:url(b.png)}')], loaded: [] }), { 'https://example.com/app/a.png': file('A', 'image/png') }],
  // A sheet the page could not read is fetched, and the files it names are taken whatever the page loaded.
  [pageOf(STYLED, { styles: [sheet(null), sheet('.b{background:url(b.png)}')], loaded: [] }), {
    'https://example.com/app/site.css': file('.a{background:url(a.png)}', 'text/css'), 'https://example.com/app/a.png': file('A', 'image/png'), 'https://example.com/app/b.png': file('B', 'image/png'),
  }],
  [pageOf(`<body>${box('videos.test')}${box('')}${box('a&amp;b')}</body>`), {}],
  [pageOf(STYLED, { styles: [sheet(null, { base: FONTS, conditions: ['@media screen'] })], fontRanges: ['U+0-FF, U+131', 'U+400-4FF'] }), {
    [FONTS]: file([face('cyrillic', 'U+0400-045F'), face('latin', 'U+0000-00FF, U+0131'), face('wild', 'u+4??'), face('any')].join('\n'), 'text/css'),
    'https://fonts.test/v1/latin.woff2': file('latin', 'font/woff2'), 'https://fonts.test/v1/wild.woff2': file('wild', 'application/font-woff2'), 'https://fonts.test/v1/any.woff2': file('any'),
  }],
  [pageOf(STYLED, { styles: [sheet(null, { base: FONTS })] }), {
    [FONTS]: file('.before{order:1}\n@import url("parts/a.css") layer(theme) supports(display:grid) screen and (min-width:600px);\n.after{order:3', 'text/css'),
    'https://fonts.test/v1/parts/a.css': file('@charset "utf-8";@import "../shared/b.css";\n.a{background:url(img/a.png)}'),
    'https://fonts.test/v1/shared/b.css': file('@import "../main.css";.b{order:2}'),
    'https://fonts.test/v1/parts/img/a.png': file('pixels', 'image/png'),
  }],
  [pageOf(STYLED, { styles: [sheet(null, { base: 'https://fonts.test/s0.css' }), sheet(null, { base: 'https://fonts.test/s0.css', conditions: ['@media print'] }), sheet(null, { base: 'https://fonts.test/none.css' })] }),
    Object.fromEntries(Array.from({ length: 8 }, (_, level) => [`https://fonts.test/s${level}.css`, file(`@import "s${level + 1}.css";.r${level}{order:${level}}`)]))],
  [pageOf('<img src="kng-image-0"><video poster="kng-image-0"></video><svg><image href="kng-image-1"></image></svg>', { images: ['https://example.com/x.ICO', 'https://example.com/y.exe?z=.png'] }), {
    'https://example.com/x.ICO': file('icon', 'text/plain'), 'https://example.com/y.exe?z=.png': file('program', 'text/plain'),
  }],
  // The page's own words that look like a place, with a number no list reaches.
  [pageOf('<img src="kng-image-99999999999999999999999"><i style="kng-style-99999999999999999999999"></i>', { images: ['https://example.com/a.png'] }), {}],
  [pageOf(STYLED, { styles: [sheet('.a{background:url(http://[bad)} .b{background:url(a.png)}', { base: 'not a base' })] }), {}],
  [pageOf(Array.from({ length: 82 }, (_, index) => `<img src="kng-image-${index}">`).join(''), { images: Array.from({ length: 82 }, (_, index) => `https://example.com/${index % 41}/${index}`) }),
    Object.fromEntries(Array.from({ length: 82 }, (_, index) => [`https://example.com/${index % 41}/${index}`, file(String(index % 3), 'image/gif')]))],
];

const shape = pageOf('x', { images: ['a'], styles: [sheet(null), sheet('b')], loaded: ['c'] });
const without = (key: string): unknown => Object.fromEntries(Object.entries(shape).filter(([name]) => name !== key));
const SHAPES: unknown[] = [
  null, 'x', 5, {}, shape, { ...shape, more: 1 }, ...Object.keys(shape).map(without),
  ...Object.keys(shape).flatMap((key) => [{ ...shape, [key]: null }, { ...shape, [key]: 7 }, { ...shape, [key]: [7] }]),
  { ...shape, fragments: ['a', null] }, { ...shape, fragments: null }, { ...shape, fragments: [5] }, { ...shape, fragments: 'a' },
  ...['css', 'base', 'conditions', 'root'].flatMap((key) => {
    const style = sheet('b') as unknown as Record<string, unknown>;
    return [{ ...shape, styles: [{ ...style, [key]: {} }] }, { ...shape, styles: [Object.fromEntries(Object.entries(style).filter(([name]) => name !== key))] }];
  }),
];

const CONDITIONS = [
  '', 'layer', 'LAYER(a.b)', 'layer()', 'layer( x )', 'layers', 'layer-x', 'layer (a)', 'layer(a)(b)', 'layer(a) screen', 'layer print', 'supports(display:grid)', 'layer(a) supports((a:b) and (c:d)) print',
  'supports(open', 'supports(a)print', 'Supports(not (a:b)) screen, print', 'screen and (min-width: 600px)', 'supports (a)', 'layer(a\u00a0)\u00a0screen', 'layer\u00e9',
];

const RULES = ['', '.a{}.b{}', '.a{}  .b{}', '@media x{.a{}\n\n .b{}}', '.a{content:"} "}\n \t\n\n.b{}', '}\u00a0}\u2028}', '\n\n\n', 'a\n \n', '/* } */.a{}/**/', '.a{background:url( "x}y.png" )} .b{}', '\r\n\r\n.a{}\r\n'];

const picture = (named: string): string | null => (named === '' ? null : named);
function shownOriginal(original: originals.OriginalInput): unknown {
  return { ...original, files: shownFiles(original.files) };
}

/** A long file by its length. */
function shownFiles(files: ArtifactFileInput[]): unknown {
  return files.map((entry) => {
    if (!('bytes' in entry)) return [entry.path, entry.copyFrom];
    const text = entry.bytes.toString('utf8');
    return [entry.path, text.length > 20_000 ? text.length : text];
  });
}

type Outcome = { ok: unknown } | { refused: boolean; error: string };
async function outcome(run: () => unknown): Promise<Outcome> {
  try {
    return { ok: await run() };
  } catch (error) {
    return { refused: (error as Error).name === 'RefusalError', error: (error as Error).message };
  }
}

const LINKS = [
  'https://example.com', ' http://EXAMPLE.com/a b?c#d ', 'example.com', '', 'ftp://example.com/', 'javascript:alert(1)', 'file:///C:/Users/dev/a.html', 'https://figma.com/x', 'https://www.FIGMA.com/design/x', 'https://notfigma.com/x', 'https://figma.com.evil.test/',
  'https://claude.ai/artifact/x', 'https://sub.claude.ai/', 'https://claude.ai.test/', '\ufeffhttps://claude.ai/\u00a0', 'https://user:pass@example.com:8443/', 'https://\u00e9xample.com/', 'http://[::1]:3000/x',
];

const FIGMA: [string, string, string][] = [
  ['https://www.figma.com/design/abc/%ZZ-Home-Page', '', ''], ['https://www.figma.com/design/abc/Caf%C3%A9-menu', '', ''], ['https://www.figma.com/', '', ''], ['https://www.figma.com/design/abc/Home/', 'png', ''],
  ...['Home \u2013 Figma', 'Home | FIGMA ', 'Home-Figma', 'Figma', ' - Figma', 'Home - Figma - Figma', 'Home \u2014 Figma', '<Home> & "co"', 'Figma - Home', '\u0007'].map((title): [string, string, string] => ['https://www.figma.com/design/abc/X-Y?node=1&a="b"', 'png', title]),
  ['https://www.figma.com/design/abc/%20%20', '', ' '], [`https://www.figma.com/design/abc/${'long-'.repeat(60)}`, '', ''],
];

const REPORT = 'https://example.com/report';
const answered = (address: unknown, status: unknown = 200, asksForPassword: unknown = false): unknown => ({ address, status, asksForPassword });
const JUDGED: [string, unknown][] = [
  [REPORT, null], [REPORT, 'text'], [REPORT, 5], [REPORT, []], [REPORT, {}], [REPORT, { throws: 'gone' }], [REPORT, answered(REPORT)], [REPORT, answered(REPORT, 404)], [REPORT, answered(REPORT, 399.5)], [REPORT, answered(REPORT, '404')],
  [REPORT, answered(REPORT, 200, true)], [REPORT, answered(REPORT, 200, 'yes')], [REPORT, answered(null, 200, true)], [REPORT, answered('nowhere', 200, true)], [REPORT, answered(`${REPORT}/`, 200, true)],
  [REPORT, answered('https://login.example.com/?next=https%3A%2F%2Fexample.com%2Freport')], [REPORT, answered('https://example.com/login?return_to=%2Freport')], [REPORT, answered('https://example.com/login?a=b', 200, true)], [REPORT, answered('https://example.com/login')],
  [REPORT, answered('https://example.com/en/report')], [REPORT, answered('https://example.com/en/report/', 200, true)], [REPORT, answered('https://example.com/report-login', 200, true)],
  ['https://example.com/', answered('https://example.com/', 200, true)], ['https://example.com/', answered('https://example.com/home', 200, true)], ['https://example.com/', answered('https://login.example.com/?next=https%3A%2F%2Fexample.com%2F')],
  ['https://example.com:8443/', answered('https://example.com/?to=example.com', 200)], ['https://example.com:8443/', answered('https://example.com/?to=example.com%3A8443')], ['https://example.com//', answered('https://example.com/', 200, true)], ['https://example.com/a//', answered('https://example.com/x/a', 200, true)],
  ['https://example.com/a?x=+b', answered('https://example.com/in?back=%2Fa&z')], ['https://example.com:443/', answered('https://example.com/')],
];

const board = (name: string, more: Partial<canvas.ClaudeBoard> = {}): canvas.ClaudeBoard => ({ file: name, title: name, width: 800, height: 600, ...more });
const marked = (name: string, more: Partial<canvas.MarkedBoard> = {}): canvas.MarkedBoard => ({ file: name, title: '', width: null, height: null, ...more });
const BOARD_LISTS: [unknown, canvas.MarkedBoard[]][] = [
  [null, []], ['x', [marked('Main.dc.html')]], [{ boards: [1], pages: 5, order: 'x' }, [marked('A.DC.HTML', { title: ' T ', width: 0.3, height: 0.2 })]],
  [{
    pages: [{ id: 'one', name: 'One' }, { id: 'two', name: 'Two' }], order: ['Later.dc.html', 'Main.dc.html', 'Gone.dc.html', 'Card.dc.html', 5, 'Main.dc.html'],
    boards: { 'Main.dc.html': { w: 1440, h: 935, title: 'How it works' }, 'Card.dc.html': { w: 100, h: 50 }, 'Later.dc.html': { w: 9000, h: 700, page: 'two' }, 'Loose.dc.html': { w: 640.4, h: 480.5 } },
  }, [marked('Unlisted.dc.html', { title: 'Only on the page', width: 700, height: 300 })]],
  [{ pages: [{ id: 'one' }, { name: 'No id' }, { id: 'three' }, null], order: ['Loose.dc.html', 'First.dc.html', 'Third.dc.html'], boards: { 'Loose.dc.html': {}, 'First.dc.html': { page: 'one' }, 'Third.dc.html': { page: 'three' }, 'Lost.dc.html': { page: 'none' } } }, []],
  [{ boards: { 'Tall.dc.html': { w: 800, h: 90_000, title: '  Line\none\t two\u0007  ' }, 'Long.dc.html': { title: 'a'.repeat(300) }, 'Wide.dc.html': { title: `${'a'.repeat(119)}\u{1F3A8}b` }, 'Space.dc.html': { title: `${'a'.repeat(119)} b` }, 'Odd.dc.html': { w: 0, h: -4, title: 7 }, 'Plain.dc.html': 'not an entry', '.dc.html': { title: '\u0085\u00a0' }, 2: {}, 1: {} } },
    [marked('Odd.dc.html', { title: 'First', width: 1 }), marked('Odd.dc.html', { title: 'From the page', width: 700, height: 350 }), marked('constructor', { width: 500 })]],
];

const CANVASES: [canvas.ClaudeBoard[], [string, string | null | number][], boolean][] = [
  [[], [], true], [[], [], false], [[board('Main'), board('Card', { width: 500 })], [['Main', '<h1>Main</h1>']], true], [[board('Main')], [['Main', '<h1>\u00e9</h1>']], false], [[board('<b>"Large"</b>')], [['<b>"Large"</b>', null]], true],
  [Array.from({ length: 60 }, (_, index) => board(`Board ${index}`)), [['Board 59', 'last']], false], [Array.from({ length: 61 }, (_, index) => board(`Board ${index}`)), [['Board 59', 'last']], true], [Array.from({ length: 65 }, (_, index) => board(`Board ${index}`)), [], false],
  [['Over', 'One', 'Two', 'Three', 'Four', 'Small'].map((name) => board(name)), [['Over', 26_214_401], ['One', 26_214_400], ['Two', 26_214_400], ['Three', 26_214_400], ['Four', 26_214_400], ['Small', '<p>small</p>']], true],
];

const SLUGS = ['Pricing Page (v2).dc.html', 'Main.DC.html', '\u65e5\u672c.dc.html', '--A--', '\u0130x \u212a.dc.html', 'a.dc.html.dc.html', ''];

const NAMES: [string, string][] = [
  ['Sums', 'Tab - Claude'], ['Claude User Content', 'Unit prices - Claude'], [' Claude User Content\u00a0', 'Unit prices\u00a0-\tClaude  '], ['', 'Unit prices - claude'], ['', 'Claude'], ['', ' - Claude'], ['claude user content', 'x'], ['\u0007', '\u0007'], ['', 'a - Claude - Claude'],
];

const BROUGHT: [unknown, unknown][] = [
  ['notes.txt', Buffer.from('hello').toString('base64')], ['a.b.html', 'PGI-_-Pg'], ['x.txt', ''], ['x.txt', '===='], ['x.txt', 'a'], ['x.txt', 'aGVsbG8=IGF0IG9uY2U='], ['x.txt', 'aG Vs\nbG8'], [null, 'aGk='], ['x.txt', null], ['', 'aGk='], ['.env', 'aGk='], ['folder/deep.md', 'IyBoaQ=='], ['\u0007.txt', 'aGk='],
];
const PATHS: [unknown, unknown][] = [
  ['Shown name.txt', '/in/a.txt'], [null, '/in/a.txt'], ['', '/in/page.html'], ['x', '/in/empty.txt'], ['x', '/in/missing.txt'], ['x', '/in'], ['x', 'in/a.txt'], ['x', null], [5, '/in/a.txt'], ['folder/z.tar.gz', '/in/a.txt'],
];

export const pages = {
  'serializer-scripts': {
    call: () => [serializer.SERIALIZE_PAGE_SCRIPT, hidden.serializePageScript(hidden.LEAVE_OUT_EDITOR_SCRIPT), serializer.serializeKitScript([]), serializer.serializeKitScript(['.a "b"', '\u2028\\\u0007$&', ...Array.from({ length: 20 }, (_, index) => `#n${index}`)])],
    inputs: [[]],
  },
  'copy-scripts': {
    call: () => [
      hidden.READ_LIST_SCRIPT, hidden.READ_MARKUP_SCRIPT, hidden.READ_FRAME_SCRIPT, hidden.LEAVE_OUT_EDITOR_SCRIPT, hidden.PAGE_ANSWER_SCRIPT, hidden.FRAME_ADDRESSES_SCRIPT, hidden.HOLDS_ONLY_A_FRAME_SCRIPT, hidden.HOLDS_ANOTHER_FRAME_SCRIPT,
    ],
    inputs: [[]],
  },
  'serialized-shapes': { call: (value: unknown) => serializer.isSerializedPage(value), inputs: SHAPES.map((value) => [value]) },
  'copied-pages': { call: copied, inputs: COPIES },
  'font-slices': {
    call: (css: string, ranges: string[]) => hidden.withoutUnusedFontSlices(css, new Set(ranges.map(hidden.fontRange))),
    inputs: ([
      [face('a', 'U+0-FF'), []], [face('a', 'U+0-FF'), ['u+0000-00ff']], [face('a', 'U+4??,U+5'), ['U+400-4FF, U+5-5']], [face('a', 'x'), ['y']], [face('a', 'U+4-'), ['U+4']], [face('a', 'U+0x1F'), ['U+1F']], [face('a', ' 12zz '), ['U+12']],
      ['@FONT-FACE\u00a0{UNICODE-RANGE : U+1}.a{}@font-face{src:x}', []], ['@font-face {unicode-range:U+1', []], ['@font-face{unicode-range:;}', []], ['@font-face{unicode-range:}', []], [`${face('a', 'U+1')}${face('b', 'U+2')}`, ['U+2']], [face('a', 'U+1'), ['U+1,U+2']],
    ] as [string, string[]][]),
  },
  'import-conditions': { call: hidden.importConditions, inputs: CONDITIONS.map((condition) => [condition]) },
  'rule-lines': { call: serializer.oneRulePerLine, inputs: RULES.map((css) => [css]) },
  'link-kinds': { call: (link: string) => outcome(() => { const { url, kind } = originals.linkKind(link); return { url: url.href, kind }; }), inputs: LINKS.map((link) => [link]) },
  'claude-hosts': { call: originals.isClaudeContentHost, inputs: ['claudeusercontent.com', 'www.ClaudeUserContent.com', 'xclaudeusercontent.com', 'claudeusercontent.com.test', ''].map((host) => [host]) },
  'link-manifests': {
    call: (title: string, width: number | null) => shownFiles([originals.linkBoardManifest(title, width ?? undefined)]),
    inputs: [['Pricing', null], ['a'.repeat(200), 1440.4], [`${'a'.repeat(119)}\u{1F3A8}`, 10], ['', 99_999]],
  },
  'figma-originals': { call: (url: string, png: string, title: string) => { const bytes = picture(png); return shownOriginal(originals.figmaOriginal(new URL(url), bytes === null ? null : Buffer.from(bytes), title)); }, inputs: FIGMA },
  'judged-pages': {
    call: (link: string, answer: unknown) => hidden.judgePage({
      mainFrame: { executeJavaScript: async () => { if (typeof answer === 'object' && answer !== null && 'throws' in answer) throw new Error(String(answer.throws)); return answer; } },
    }, new URL(link)),
    inputs: JUDGED,
  },
  'claude-board-lists': { call: canvas.canvasBoardList, inputs: BOARD_LISTS },
  'claude-board-slugs': { call: canvas.boardSlug, inputs: SLUGS.map((name) => [name]) },
  'claude-board-addresses': { call: (files: string[]) => [...hidden.boardAddresses(files.map((name) => board(name)))], inputs: [[['Dup A.dc.html', 'Dup-A.dc.html', '\u65e5\u672c.dc.html', 'Unique.dc.html']], [[]]] },
  'claude-canvas-files': {
    call: (boards: canvas.ClaudeBoard[], read: [string, string | null | number][], listRead: boolean) => shownFiles(canvas.canvasOriginalFiles(boards, new Map(read.map(([name, html]) => [name, typeof html === 'number' ? 'a'.repeat(html) : html])), listRead)),
    inputs: CANVASES,
  },
  'claude-names': { call: (title: string, tab: string) => frame.claudeArtifactName(title, { getTitle: () => tab } as never), inputs: NAMES },
  'brought-files': { platform: 'linux', call: (name: unknown, data: unknown) => outcome(async () => shownOriginal(await originals.originalFromFile(name, data))), inputs: BROUGHT },
  'brought-paths': {
    platform: 'linux', files: { '/in/a.txt': 'hello', '/in/page.html': '<p>hi</p>', '/in/empty.txt': '' },
    call: (name: unknown, from: unknown) => outcome(async () => shownOriginal(await originals.originalFromPath(name, from))), inputs: PATHS,
  },
};
