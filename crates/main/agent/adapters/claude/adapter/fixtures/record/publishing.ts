import { CLAUDE_ARTIFACT_PUBLISHING } from '../../../../../../../../src/main/agent/adapters/claude/artifact-publishing';
import { boardSheet, designCanvasFiles } from '../../../../../../../../src/main/agent/adapters/claude/design-canvas';
import type { FlatBoard, PublishCallsInput } from '../../../../../../../../src/main/agent/shared/artifact-publishing';
import { each } from './disk';

const sheets = [
  'html, body { margin: 0 } :root{--ink:#111} body.dark > main{color:red}', '@media (min-width:600px){body{padding:8px}}', '@SCOPE (html) to (body){:ROOT{a:b}}', '@scoped html{body{}}', ' \n@scope(body){}',
  '.body{font:body}', '#html .card-body{}', '[data-part=body]{}', 'tbody{}', 'main{--body:html;grid-area:body}', '@keyframes body{from{top:0}}', ':root-x{} :root-{} a:root{}',
  'p::after{content:"{{name}} </style>"}@media print{{p{top:0}}', "body::before{content:'html{'}HTML[lang=\"html\"]{}", 'body/* html{ */html{} body', 'body;html{a:url(html)}', 'body("x"),body\\:a,x\\body,body|a,a|body{}', 'a{b:url(</style)}', '', '@import "x";body{}', 'élan body,bodyé{}',
];

type Texts = [string, string][];
type Board = Omit<FlatBoard, 'files'> & { files: Texts };
const flat = (overrides: Partial<Board> = {}): Board => ({
  title: 'Cart', width: 800, height: 600, rootAttributes: [], bodyAttributes: [], rootFontSize: '16px', bodyBackground: null, plainWhite: true, css: 'p{color:red}', html: '<p>Board</p>', files: [], ...overrides,
});
const ATTACK = '16px</style><script>alert(1)</script>{{name}}';
const fontCss = '@font-face{src:url(./files/a.woff2)}@font-face{src:url("./files/b.OTF")}p{background:url(./files/c.png)}';
const canvases: Board[][] = [
  [], [flat()], [flat(), flat({ title: 'Pay & "go"', width: 799.5, height: 450.2 }), flat({ plainWhite: false, title: '{{x}}' })],
  [flat({ rootFontSize: ATTACK, bodyBackground: ATTACK })], [flat({ html: '<p>{{html}}{{{</p>' })],
  [flat({ rootAttributes: [['class', 'a "b"'], ['STYLE', ' color:red; '], ['style', 'x:y'], ['1bad', 'x'], ['data-x', '{{root}}'], ['on click', 'x'], ['é', 'x'], ['xml:lang', '<&\'>']], bodyAttributes: [['style', '']] })],
  [flat({ bodyAttributes: [['style', 'color:red;;'], ['id', 'b']] })],
  [flat({ css: fontCss, files: [['files/a.woff2', 'font a'], ['files/b.OTF', 'font b'], ['files/c.png', 'picture'], ['files/d.ttf', 'font d'], ['files/.woff', 'x']] })],
  [flat({ files: [['a.png', 'one'], ['b.png', 'two']] }), flat({ files: [['a.png', 'three'], ['Main.dc.html', 'mine'], ['canvas.json', '{}']] })],
  ...[39.5, 39.4, 40, 8000, 8000.4, 8000.5, 0, -50].map((width) => [flat({ width })]), ...[39, 39.1, 40, 8000, 8000.1].map((height) => [flat(), flat({ height })]),
  [flat({ css: ['woff', 'ttf', 'otf', 'WOFF2'].map((kind) => `@font-face{src:url(./files/e.${kind})}`).join(''), files: ['woff', 'ttf', 'otf', 'WOFF2'].map((kind): [string, string] => [`files/e.${kind}`, `font ${kind}`]) })],
];

const MEGABYTE = 1024 * 1024;
const input = (overrides: Partial<PublishCallsInput>): PublishCallsInput => ({ form: 'page', folder: '.kangentic/drawings/1', title: 'Say "hi"', files: [{ path: 'index.html', bytes: 10 }], previous: null, ...overrides });
const previous = (...removedFiles: string[]) => ({ url: 'https://claude.ai/artifact/A1', removedFiles });
const many = (count: number, bytes: number) => Array.from({ length: count }, (_, index) => ({ path: `f/${index}.png`, bytes }));
const canvas = [{ path: 'project/canvas.json', bytes: MEGABYTE }, { path: 'project/Main.dc.html', bytes: 5 }];
const publishes: PublishCallsInput[] = [
  input({}), input({ files: [{ path: 'b.png', bytes: 1 }, { path: 'index.html', bytes: 10 }, { path: '7', bytes: 1 }, { path: '1', bytes: 1 }] }), input({ previous: previous() }), input({ previous: previous('old.png', 'index.html') }), input({ files: [] }),
  input({ form: 'canvas', files: canvas }), input({ form: 'canvas', files: canvas, previous: previous('project/Board-2.dc.html') }), input({ form: 'canvas', files: [...canvas, ...many(3, 8 * MEGABYTE)] }),
  input({ files: [{ path: 'index.html', bytes: 10 }, ...many(5, 20 * MEGABYTE)] }), input({ files: [{ path: 'index.html', bytes: 10 }, ...many(255, 1)], previous: previous('gone') }), input({ files: [{ path: 'index.html', bytes: 10 }, ...many(254, 1)] }),
  input({ form: 'canvas', files: [{ path: 'project/canvas.json', bytes: 17 * MEGABYTE }, { path: 'a', bytes: 0 }, { path: 'b', bytes: 0 }] }),
];

export default {
  'board-sheet': { call: boardSheet, inputs: each(sheets) },
  'design-canvas': {
    now: '2026-01-01T00:00:00.000Z',
    call: (title: string, boards: Board[]) => designCanvasFiles(title, boards.map((board) => ({ ...board, files: board.files.map(([path, text]) => ({ path, bytes: Buffer.from(text) })) })))?.map((file) => [file.path, file.bytes.toString()]) ?? null,
    inputs: canvases.map((boards): [string, Board[]] => ['Checkout "é"', boards]),
  },
  'publish-tool': { call: () => [CLAUDE_ARTIFACT_PUBLISHING.tool, CLAUDE_ARTIFACT_PUBLISHING.limits], inputs: [[]] },
  'publish-calls': { call: (given: PublishCallsInput) => CLAUDE_ARTIFACT_PUBLISHING.calls(given), inputs: each(publishes) },
};
