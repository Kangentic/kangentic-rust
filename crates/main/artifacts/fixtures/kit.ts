/** The design kit and the canvas sheet, over a folder in memory. */
import {
  FRAGMENT_NAME, MAX_BUILD_KITS, ageText, chooseKitToCopy, copiedKitAnswer, copyKitInto, kitAnswer, kitStylesBytes, listKitRecords, originKitKey,
  pageSlug, parseKitRecord, withoutUnusedKit, writeDesignKit, type KitKey, type KitPick, type KitRecord, type KitSource, type KitWriteResult,
} from '../../../../src/main/artifacts/local/design-kit';
import * as designKit from '../../../../src/main/artifacts/local/design-kit';
import { CANVAS_SHEET, withCanvasSheet, writeCanvasSheet } from '../../../../src/main/artifacts/local/canvas-sheet';
import type { ArtifactFileInput } from '../../../../src/main/artifacts/local/local-artifact-store';
import { MemoryFs, ROOT } from './memory';

interface Capture {
  url: string;
  sheets: string[];
  page?: string;
  fragments?: (string | null)[];
  assets?: Record<string, string>;
  picks?: KitPick[];
}
type Step =
  | ['put', file: string, text: string]
  | ['fail', call: string]
  | ['write', capture: Capture, target: KitKey, now: string, source: KitSource]
  | ['copy', key: string]
  | ['list']
  | ['styles', key: string]
  | ['sheet'];

const DRAWINGS = `${ROOT}/drawings/task-1`;
const NOW = '2026-12-24T13:05:00.000Z';

async function kitSteps(steps: Step[]): Promise<unknown> {
  const memory = new MemoryFs();
  const run = async (step: Step): Promise<unknown> => {
    switch (step[0]) {
      case 'put': return void memory.files.set(`${ROOT}/${step[1]}`, Buffer.from(step[2]));
      case 'fail': return void memory.failAt.add(step[1]);
      case 'write': {
        const [, { url, sheets, page, fragments, assets, picks }, target, now, source] = step;
        const kit = { sheets, page: page ?? `<main>${url}</main>`, fragments: fragments ?? [], assets: new Map(Object.entries(assets ?? {}).map(([name, text]) => [name, Buffer.from(text)])) };
        const result: KitWriteResult = await writeDesignKit(memory, { url, kit, picks: picks ?? [] }, target, new Date(now));
        return { result, answer: kitAnswer(result, '/work/drawings/task', source, new Date(NOW)) };
      }
      case 'copy': return void await copyKitInto(memory, step[1], memory, DRAWINGS);
      case 'list': return { records: await listKitRecords(memory), line: (await listKitRecords(memory)).map((designKit as unknown as { kitLine: (record: KitRecord) => string }).kitLine) };
      case 'styles': return kitStylesBytes(memory, step[1]);
      case 'sheet': return writeCanvasSheet(memory, DRAWINGS);
    }
  };
  const answers: unknown[] = [];
  for (const step of steps) {
    try {
      answers.push({ ok: (await run(step)) ?? null });
    } catch (error) {
      answers.push({ error: (error as Error).message });
    }
  }
  return { answers, tree: Object.fromEntries(Object.entries(memory.tree()).map(([file, text]) => [file, text === CANVAS_SHEET ? '<the sheet>' : text])) };
}

const COMMIT = `7d41e09${'a'.repeat(33)}`;
const KEY = '7d41e09';
const build = (key = KEY, dirty = false): KitKey => ({ key, build: { commit: COMMIT, dirty } });
const ORIGIN: KitSource = { kind: 'origin' };
const BOARD = 'http://localhost:5173/board';
const SETTINGS = 'http://localhost:5173/settings';
const minute = (count: number): string => `2026-12-17T10:${String(count).padStart(2, '0')}:00.000Z`;
const write = (capture: Capture, target: KitKey = build(), now = minute(0), source: KitSource = ORIGIN): Step => ['write', capture, target, now, source];
const FONT = { '0123456789abcdef.woff2': 'font bytes' };
const card: KitPick = { name: 'card', selector: '.card' };
const tabs: KitPick = { name: 'tabs', selector: 'nav' };

const KIT_STEPS: Step[][] = [
  [
    write({ url: BOARD, sheets: ['.a{color:red}', '.shared{x:1}'], fragments: ['<div class="card"\n>Card</div\n>', null], assets: FONT, picks: [card, { name: 'missing', selector: '.nothing' }, { name: 'later', selector: 'x' }] }),
    write({ url: SETTINGS, sheets: ['.shared{x:1}', '.b{color:blue}', '.b{color:blue}'], fragments: ['<nav>Tabs</nav>'], assets: { ...FONT, 'fedcba9876543210.woff2': 'new font' }, picks: [tabs] }, build(), minute(5), { kind: 'served', startedAt: '2026-12-24T13:00:00.000Z' }),
    write({ url: SETTINGS, sheets: ['.b{color:blue}'], fragments: ['<div>New card</div>'], picks: [card] }, build(KEY, true), minute(6), { kind: 'other-task' }),
    ['list'], ['styles', KEY], ['styles', 'none'], ['copy', KEY], ['copy', KEY],
    ['put', 'drawings/task-1/kit/assets/gone.woff2', 'lost'], ['put', 'drawings/task-1/kit/mine.png', 'mine'], ['put', 'drawings/task-1/kit-markup/old.txt', 'old'], ['put', `builds/${KEY}/pages/stray.html`, 'stray'], ['copy', KEY],
  ],
  [write({ url: BOARD, sheets: ['.a{}'] }, { key: '../x', build: null }), write({ url: BOARD, sheets: ['.a{}'] }, { key: 'con', build: null }), write({ url: 'https://app.test/2026', sheets: [], page: 'é🎨'.repeat(400) }, { key: 'console-1', build: null }), ['copy', 'none'], ['copy', 'console-1']],
  [['put', 'styles.css', '.old{}'], ['put', 'kit.json', '{"url":"http://old/"}'], ['put', 'pages/old.html', 'old'], ['put', 'assets/a.png', 'x'], ['put', 'notes.txt', 'kept'], write({ url: BOARD, sheets: ['.a{}'] }), ['put', 'kit.json', '{}'], write({ url: SETTINGS, sheets: ['.a{}'] }), write({ url: BOARD, sheets: ['.b{}'] }, build('1234abc'))],
  [['put', 'pages/old.html', 'old'], write({ url: BOARD, sheets: ['.a{}'] })],
  [...Array.from({ length: MAX_BUILD_KITS + 1 }, (_, index): Step => write({ url: BOARD, sheets: [`.k${index}{}`] }, build(`build-${index}`), minute(index + 10))), write({ url: BOARD, sheets: ['.late{}'] }, build('build-late'), minute(0)), ['put', 'builds/interrupted/pages/half.html', 'half'], ['put', 'builds/garbled/kit.json', 'garbage {'], ['put', 'builds/Not A Key/x', 'kept'], ['put', 'builds/file', 'kept'], write({ url: BOARD, sheets: ['.k6{}'] }, build('build-6'), minute(30)), ['list']],
  [['put', `builds/${KEY}/kit.json`, 'garbage {'], ['put', `builds/${KEY}/pages/old.html`, 'old'], ['put', `builds/${KEY}/styles.css`, '.left{}'], write({ url: BOARD, sheets: ['.a{}'] }), ['copy', KEY]],
  [write({ url: BOARD, sheets: ['.a{color:red}.b{color:blue}'] }), write({ url: SETTINGS, sheets: ['.a{color:red}'] }), ['put', `builds/${KEY}/styles.css`, '.x{}\n.lines{\n}\n.y{}'], write({ url: SETTINGS, sheets: ['.lines{\n}', 'x{}', '.y{}', '.z{}'] }), ['put', `builds/${KEY}/styles.css`, ''], write({ url: SETTINGS, sheets: ['.new{}'] })],
  [write({ url: BOARD, sheets: ['.a{}'], fragments: ['<div>x</div>'], picks: [{ name: 'tricky', selector: 'a[title="-->"]' }] }), write({ url: 'http://localhost/x--y---z', sheets: [], fragments: ['x'], picks: [card] })],
  [write({ url: BOARD, sheets: ['.a{}'], fragments: ['<div>Card</div>'], picks: [card] }), ['fail', 'writeFile:/fragments/tabs.html'], write({ url: SETTINGS, sheets: ['.b{}'], fragments: ['<nav>Tabs</nav>'], picks: [tabs] }), ['list']],
  [write({ url: 'http://localhost/z', sheets: [] }), write({ url: 'http://localhost/10', sheets: [] }), write({ url: 'http://localhost/9', sheets: [], fragments: ['a', 'b'], picks: [{ name: 'z', selector: 'z' }, { name: '1', selector: 'one' }] }), ['copy', KEY]],
  // What a kit.json holds besides what the app knows, before and after the next capture.
  [
    ['put', `builds/${KEY}/styles.css`, '.a{}'],
    ['put', `builds/${KEY}/kit.json`, JSON.stringify({ more: 1, key: KEY, url: BOARD, capturedAt: '2026-12-17T13:05:00.000Z', build: { commit: COMMIT, dirty: false }, sheets: [{ media: 'print', source: BOARD, hash: 'abc' }], pages: { board: BOARD }, fragments: { card: { page: 'board', selector: '.card', note: { by: 'hand' } } } })],
    ['list'], write({ url: SETTINGS, sheets: ['.b{}'], fragments: ['<nav>Tabs</nav>'], picks: [tabs] }), ['list'],
  ],
  [['put', `builds/${KEY}/kit.json`, `\uFEFF${JSON.stringify({ key: KEY, url: BOARD, capturedAt: '2026-12-17T13:05:00.000Z', build: null, sheets: [], pages: {}, fragments: {} })}`], ['list']],
  [['sheet'], ['sheet'], ['put', 'drawings/task-1/kangentic-canvas.css', '/* changed */'], ['sheet']],
];

const record = (values: object = {}): KitRecord => ({
  key: KEY, url: BOARD, capturedAt: '2026-12-17T13:05:00.000Z', build: { commit: COMMIT, dirty: false }, sheets: [{ hash: 'abc', source: BOARD }],
  pages: { board: BOARD, settings: BOARD }, fragments: { card: { selector: '.card', page: 'board' } }, ...values,
});
const without = (key: string): object => Object.fromEntries(Object.entries(record()).filter(([name]) => name !== key));
const RECORDS: (string | null)[] = [
  null, '', 'not json {', '[]', 'null', '5',
  ...[
    record(), record({ key: 'origin-localhost-5173', build: null }), record({ extra: 1, build: { commit: 'abcdef0', dirty: true, more: 1 } }), record({ pages: { z: 'z', 10: 'ten', 9: 'nine', '01': 'x' } }), record({ sheets: [], pages: {}, fragments: {} }),
    ...['key', 'url', 'capturedAt', 'build', 'sheets', 'pages', 'fragments'].map(without),
    ...['../x', 'a/b', 'A', '', '-a', 4, 'aux', 'com1', 'com0', 'com10', 'a'.repeat(80), 'a'.repeat(81)].map((key) => record({ key })),
    ...['zzzzzzz', 'abc12', 'abc1234; rm', 7, '', 'a'.repeat(64), 'a'.repeat(65)].map((commit) => record({ build: { commit, dirty: false } })),
    record({ build: { commit: COMMIT, dirty: 'yes' } }), record({ build: { commit: COMMIT } }), record({ build: 'main' }),
    record({ sheets: [{ hash: 'abc' }] }), record({ sheets: 'x' }), record({ sheets: [null] }), record({ pages: { index: 4 } }), record({ pages: { A: 'u' } }), record({ pages: { ['a'.repeat(64)]: 'u' } }), record({ pages: { ['a'.repeat(65)]: 'u' } }), record({ fragments: { card: 'x' } }), record({ fragments: { card: { selector: '.card' } } }), record({ fragments: { '../x': { selector: 's', page: 'p' } } }),
    record({ url: 5 }), record({ capturedAt: 'yesterday' }), record({ capturedAt: '2026-12-17' }), record({ capturedAt: 5 }),
  ].map((value) => JSON.stringify(value)),
  `\uFEFF${JSON.stringify(record())}`,
];

const URLS = [
  'http://localhost:5173/', 'http://localhost:5173/demo/stage.html', 'http://localhost:5173/demo/stage.HTM?x=1', 'http://localhost:5173/#/settings/agents', 'http://localhost:5173/#section', 'http://localhost:5173/a.html#/b.html', 'http://localhost:5173/a#/b.html', 'not a url', '',
  'http://localhost:5173/con', 'http://localhost:5173/aux/', 'http://localhost:5173/console', 'http://localhost:5173/caf%C3%A9 x', `http://localhost/${'ab-'.repeat(30)}`, `http://localhost/${'abcdefghi-'.repeat(6)}z`, 'file:///C:/x/y.html', 'about:blank', 'data:text/html,hi',
  'http://app.test/x', 'http://app.test:80/x', 'https://App.Test/x', 'https://app.test:443/', 'https://app.test:8443/', 'http://[::1]:3000/', 'http://bücher.example/', `http://${'a'.repeat(50)}.${'b'.repeat(50)}.test/`,
];

type Held = [path: string, text: string | null];
const inputs = (files: Held[]): ArtifactFileInput[] => files.map(([path, text]) => (text === null ? { path, copyFrom: { place: 'local', path: `/mock/${path}`, size: 10 } } : { path, bytes: Buffer.from(text) }));
const names = (files: readonly ArtifactFileInput[]): string[] => files.map((file) => file.path);

const SAVES: Held[][] = [
  [['board.html', '<link rel="stylesheet" href="kit/styles.css"><img src="kit/assets/aaaa.svg">'], ['kit/styles.css', '@font-face{src:url("assets/bbbb.woff2")}'], ['kit/assets/aaaa.svg', ''], ['kit/assets/bbbb.woff2', ''], ['kit/assets/cccc.png', '']],
  [['report.html', '<h1>Report</h1>'], ['kit/styles.css', '@font-face{src:url("assets/bbbb.woff2")}'], ['kit/assets/bbbb.woff2', '']],
  [['board.css', '@import "kit/styles.css";'], ['kit/styles.css', 'a{}']],
  [['boards/a.HTML', '<link rel="stylesheet" href="../kit/styles.css">'], ['KIT/Styles.css', 'a{}'], ['kit/assets/A.png', '']],
  [['board.html', '<link href="kit/styles.css"><img src="kit/assets/aa.png">'], ['kit/styles.css', 'a{}'], ['kit/assets/aa.png', ''], ['kit/assets/a.png', ''], ['kit/assets/a+a(1).png', '']],
  [['board.html', '<link href="kit/styles.css"><img src="kit/assets/clip.png">'], ['kit/styles.css', ''], ['kit/assets/clip.png', null], ['kit/assets/other.png', null]],
  [['board.html', null], ['kit/styles.css', '']],
  [['board.html', 'x'], ['picture.png', '']],
  [['board.html', '<img src="kit/a.png">'], ['kit/a.png', '']],
  [['board.html', '<link href="kit/styles.css">'], ['boards/a.html', '<img src="../kit/assets/x.png">'], ['kit/styles.css', 'a{}'], ['kit/assets/x.png', ''], ['kit/assets/y.png', '']],
];

const SHEET = 'kangentic-canvas.css';
const LINKS: Held[][] = [
  [['boards/a.html', `<link rel="stylesheet" href="../${SHEET}?v=2">`]],
  [['a.html', `<link href="${SHEET}">`], [SHEET, '/* mine */']],
  [['a.html', `<link href="${SHEET}">`], ['Kangentic-Canvas.css', '/* mine */']],
  [['a.html', '<link href="https://example.com/kangentic-canvas.css">'], ['b.html', `<link href="/${SHEET}">`], ['c.html', `<link href="../../${SHEET}">`], ['d.txt', `href="${SHEET}"`]],
  [['boards/a.html', `<link HREF = ' other/${SHEET} '><link href="${SHEET}#x">`], ['boards/b.htm', `<link href="./other/../${SHEET}">`], ['c.html', `<link href="${SHEET}/">`], ['d.html', null]],
  [['a.html', `<a data-href="x/${SHEET}"><a xhref="y/${SHEET}"><a href=${SHEET}><a href="${SHEET}'>`]],
];

const chosen = (key: string, commit: string | null): KitRecord => record({ key, build: commit === null ? null : { commit, dirty: false } });
const newest = chosen('newest1', '2222222');
const middle = chosen('middle1', '3333333');
const served = chosen('served1', '1111111');
const origin = chosen('origin-app-test-80', null);

export const kit = {
  'kit-steps': { call: kitSteps, inputs: KIT_STEPS.map((steps) => [steps]) },
  'kit-records': { call: (text: string | null) => parseKitRecord(text === null ? null : Buffer.from(text)), inputs: RECORDS.map((text) => [text]) },
  'kit-record-lists': { call: (text: string) => parseKitRecord(Buffer.from(text)) !== null, inputs: [{ pages: [] }, { fragments: [] }, { pages: ['a', 'b'] }, { pages: [1] }, { fragments: [{ selector: 'a', page: 'b' }] }, { pages: 5 }, { fragments: 'x' }].map((values) => [JSON.stringify(record(values))]) },
  'kit-names': { call: (url: string) => [pageSlug(url), originKitKey(url)], inputs: URLS.map((url) => [url]) },
  'fragment-names': { call: (name: string) => FRAGMENT_NAME.test(name), inputs: ['task-card', 'a', 'a'.repeat(48), 'console', 'com10', 'lpt10', 'a'.repeat(49), '-a', 'a/b', 'a.b', '../x', 'Card', '', 'con', 'nul', 'aux', 'prn', 'com1', 'lpt9', 'a\n'].map((name) => [name]) },
  'kit-ages': {
    call: (iso: string, now: string) => ageText(iso, new Date(now)),
    inputs: ['12:59:40', '13:30:00', '12:59:00', '12:55:00', '12:00:01', '12:00:00', '11:00:00', '00:00:00'].map((time) => [`2026-12-17T${time}.000Z`, '2026-12-17T13:00:00.000Z']).concat([['2026-12-14T13:00:00.000Z', '2026-12-17T13:00:00.000Z'], ['2026-12-16T13:00:00.000Z', '2026-12-17T13:00:00.000Z'], ['not a date', '2026-12-17T13:00:00.000Z']]),
  },
  'kit-copied-answers': {
    call: (held: KitRecord, onBranch: boolean, stylesBytes: number | null) => copiedKitAnswer({ record: held, onBranch }, '/work/drawings/task', stylesBytes, new Date(NOW)),
    inputs: [[record(), true, 2048], [record({ build: { commit: COMMIT, dirty: true } }), true, null], [record({ build: null }), false, 1023], [record({ capturedAt: '2026-12-17', pages: {}, fragments: {} }), false, 1536]],
  },
  'kit-choices': {
    call: async (records: KitRecord[], servedKey: string | null, branch: string[]) => {
      const asked: string[] = [];
      const choice = await chooseKitToCopy(records, servedKey, async (commit) => { asked.push(commit); return branch.includes(commit); });
      return { choice: choice && [choice.record.key, choice.onBranch], asked };
    },
    inputs: [
      [[origin, newest, middle, served], 'served1', ['2222222']], [[origin, newest, middle], null, ['3333333']], [[origin, newest, middle], null, ['2222222', '3333333']],
      [[origin, newest, middle], null, []], [[origin, newest, middle], 'no-such-key', []], [[origin], null, []], [[], null, []], [[], 'served1', []],
    ],
  },
  'kit-unused': { call: (files: Held[]) => names(withoutUnusedKit(inputs(files))), inputs: SAVES.map((files) => [files]) },
  'canvas-sheet-links': { call: (files: Held[]) => names(withCanvasSheet(inputs(files))), inputs: LINKS.map((files) => [files]) },
  'canvas-sheet': { call: () => CANVAS_SHEET, inputs: [[]] },
};
