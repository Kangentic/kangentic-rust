// What the agent reads when the user sends it a page. Most cases are those of tests/unit/browser-payload.test.ts.
import {
  buildAnnotationsPayload, buildPromptPayload, describeDrawing, formatAncestors, formatStyles, isCrossDrivePath, isMeaningfulStyle, isTrivialWrapper, isValidSessionId, pngWidth, validAnnotationInputs,
} from '../../../../../../src/main/ipc/handlers/browser-payload';
import type { BrowserAnnotationSendInput, BrowserAnnotationStroke, BrowserCaptureInput, BrowserPickedElement } from '../../../../../../src/shared/types';

const element = (more: Partial<BrowserPickedElement> = {}): BrowserPickedElement => ({
  selector: 'button.primary', tagName: 'BUTTON', classes: [], role: 'button', accessibleName: 'Submit', text: 'Submit', rect: { x: 10, y: 20, width: 100, height: 40 }, computedStyles: {}, outerHTML: '<button class="primary">Submit</button>', ancestors: [], ...more,
});
export const annotation = (more: Partial<BrowserAnnotationSendInput> = {}): BrowserAnnotationSendInput => ({
  number: 1, note: 'Make this primary', url: 'https://example.com', onPage: true, inViewport: true, items: [{ id: 'item-1', kind: 'element', element: element() }], captureId: null, ...more,
});
export const input = (more: Partial<BrowserCaptureInput> = {}): BrowserCaptureInput => ({
  sessionId: 'aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee', taskId: 't', cwd: '/p', url: 'https://example.com', pngBase64: 'abc123', annotations: [], viewport: null, selectedText: '', note: '', ...more,
});

/** The start of a PNG so wide. */
export const png = (width: number, more: { length?: number; chunk?: string } = {}): string => {
  const header = Buffer.alloc(more.length ?? 24);
  Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]).copy(header, 0);
  header.write(more.chunk ?? 'IHDR', 12, 'ascii');
  if (header.length >= 24) header.writeUInt32BE(width, 16);
  return header.toString('base64');
};

type Captures = Array<[string, string]>;
const payloadOf = (of: BrowserCaptureInput, captures: Captures = []) => buildAnnotationsPayload(of, {
  screenshot: '.kangentic\\sessions\\s\\captures\\capture-1.png', captures: new Map(captures), details: '.kangentic\\sessions\\s/captures/annotations-1.xml',
});
const items = (...of: Array<Partial<BrowserPickedElement>>): BrowserAnnotationSendInput['items'] => of.map((more, index) => ({ id: `e${index}`, kind: 'element', element: element(more) }));
const drawing = (...strokes: BrowserAnnotationStroke[]): BrowserAnnotationSendInput['items'] => [{ id: 'd', kind: 'drawing', strokes }];
const sent = (annotations: BrowserAnnotationSendInput[], more: Partial<BrowserCaptureInput> = {}, captures: Captures = []): [BrowserCaptureInput, Captures] => [input({ annotations, ...more }), captures];
const [B, C] = ['bbbbbbbbbbbbbbbb', 'cccccccccccccccc'];
const view = { width: 1280, height: 720, scrollX: 0, scrollY: 640 };
const markup = (count: number) => `<div>${'<span>x</span>'.repeat(count)}</div>`;
const six = Array.from({ length: 6 }, (_, index) => annotation({ number: index + 1, note: `Note ${index + 1}`, items: items({ outerHTML: markup(200), computedStyles: { color: 'red' } }) }));
/** A note that makes the message so long, in all. */
const whole = (length: number, more: Partial<BrowserPickedElement>): BrowserAnnotationSendInput[] => {
  const short = payloadOf(input({ annotations: [annotation({ note: 'n', items: items(more) })] }));
  return [annotation({ note: 'n'.repeat(length - short.payload.length + 1), items: items(more) })];
};
const styled = { computedStyles: { color: 'red' } };

const PAYLOADS = [
  sent([]), sent([annotation()], { viewport: view }), sent([annotation({ note: 'First' }), annotation({ number: 2, note: ' \n', items: drawing([{ x: 10, y: 20 }, { x: 40, y: 60 }]) }), annotation({ number: 3, items: [] })], { note: '  Look at <this>  ' }),
  sent([annotation({ note: 'a & "b"\u00a0', items: items({ testId: 'save', id: 'x"y', selector: 'button[data-testid="save"]', classes: ['btn', '<primary>'], accessibleName: '  A <b> ', text: ' Other ', rect: { x: -0.5, y: 2.5, width: 0.4, height: 1e21 } }) })]),
  sent([annotation({ items: items({ role: '', accessibleName: '', text: undefined, testId: '', id: '', outerHTML: '' }, { accessibleName: undefined, text: ' Submit ', role: undefined }, { accessibleName: ' Submit' }) })]),
  sent([annotation({ number: 3, url: 'https://example.com/a?b&c', onPage: false, inViewport: false }), annotation({ number: 4, url: '' })]),
  // The pictures of what the screenshot does not show.
  sent([annotation({ captureId: 'aaaaaaaaaaaaaaaa' }), annotation({ number: 2, inViewport: false, captureId: B }), annotation({ number: 5, inViewport: false, captureId: C, url: 'https://example.com/other' }), annotation({ number: 3, inViewport: false, captureId: B, url: 'https://example.com/other' }), annotation({ number: 6, inViewport: false, captureId: 'dddddddddddddddd' })], {}, [[C, 'annotation-5.png'], [B, 'caps\\annotation-2.png']]),
  sent([annotation({ inViewport: false, captureId: B, url: '' })], {}, [[B, 'b.png']]),
  // Everything an element has.
  sent([annotation({ items: items({ computedStyles: { color: 'red', width: '1px', 'font-family': '"Inter"' }, ancestors: [{ tagName: 'FORM', classes: [] }, { tagName: 'DIV', id: 'a', testId: 'b', classes: ['c', 'd', 'e', 'f'], role: 'main' }], outerHTML: '<div>\n  <b>é</b>\r\n</div>' }) })]),
  sent(six), sent(six, { note: 'All of them', selectedText: 'Some text', viewport: view }),
  ...[5999, 6000, 6001].map((length) => sent(whole(length, styled))), sent(whole(6001, {})), sent([annotation({ note: 'word '.repeat(6000), items: drawing([{ x: 1, y: 2 }, { x: 3, y: 4 }]) })]),
  // The size of the page.
  ...[{ ...view, width: 0 }, { ...view, height: -1 }, { ...view, width: NaN }, { ...view, scrollX: NaN }, { ...view, scrollY: Infinity }, { width: 800.5, height: 600.49, scrollX: -0.5, scrollY: 1.5 }].map((viewport) => sent([annotation()], { viewport, pngBase64: png(1920) })),
  ...[1920, 1280, 1283, 1287, 3, 0, 4_294_967_295].map((width) => sent([annotation()], { viewport: view, pngBase64: png(width) })),
  ...[' ', 'x'.repeat(800), `${'x'.repeat(801)}`, `  ${'é'.repeat(799)}<b>`, 'a "b"'].map((selectedText) => sent([annotation()], { selectedText })),
];

const good = annotation({ number: 3 });
const CANDIDATES: unknown[] = [
  [...[1.5, 0, -1, 101, '2', NaN, Number.MAX_SAFE_INTEGER + 2, null].map((number) => ({ ...good, number })), good, annotation({ number: 100 }), { ...good, number: 1.0 }],
  [{ ...good, items: [{ id: 'x', kind: 'element' }] }, { ...good, captureId: '../x' }, { ...good, captureId: undefined }, { ...good, captureId: B }, null, 'x', []],
  [{ ...good, note: 1 }, { ...good, url: null }, { ...good, onPage: 'true' }, { ...good, inViewport: undefined }, { ...good, items: {} }, { ...good, items: [] }, { ...good, items: drawing([{ x: 1, y: 2 }]) }],
  'nope', null, undefined, {}, [],
];

export default {
  'annotation-payloads': { call: payloadOf, inputs: PAYLOADS },
  'prompt-payloads': {
    call: buildPromptPayload,
    inputs: [
      [input(), 'relative/path.png'], [input({ note: '  Is this <b>?  ' }), '.kangentic\\sessions\\a\\capture-1.png'], [input({ url: 'https://example.com/?a&b' }), 'p.png'],
      ...['a'.repeat(800), 'x'.repeat(801), ' é ', ' '].map((selectedText): [BrowserCaptureInput, string] => [input({ selectedText }), 'p.png']),
    ] as Array<[BrowserCaptureInput, string]>,
  },
  'annotation-inputs': { call: (value: unknown) => validAnnotationInputs(value).map(({ number, captureId, items: of }) => [number, captureId, of.length]), inputs: CANDIDATES.map((value): [unknown] => [value]) },
  'payload-styles': {
    call: (styles: Record<string, string>) => [formatStyles(styles), Object.entries(styles).map(([key, value]) => isMeaningfulStyle(key, value))],
    inputs: [
      {}, { width: '100px', height: '50px', display: 'block' }, { color: '', outline: 'none', overflow: 'auto', margin: '0px', 'font-weight': '1', background: 'transparent', padding: '0px 0px 0px 0px', border: '0px solid red', opacity: '1', 'letter-spacing': 'normal', position: 'static', order: '0', a: 'rgba(0, 0, 0, 0)', b: 'rgb(0, 0, 0, 0)' },
      { color: 'rgb(255, 0, 0)', 'font-size': '16px', border: '1px solid black', opacity: '0.5', 'border-top': '0px solid red', Width: '1px' },
    ].map((styles): [Record<string, string>] => [styles]),
  },
  'payload-ancestors': {
    call: formatAncestors,
    inputs: [
      [], [{ tagName: 'DIV', classes: [] }], [{ tagName: 'SECTION', id: 'main', testId: 'a"b', classes: ['a', 'b', 'c', 'd'], role: 'navigation' }, { tagName: 'İ', id: '', testId: '', classes: ['x'], role: '' }],
    ].map((ancestors): [BrowserPickedElement['ancestors']] => [ancestors]),
  },
  'trivial-wrappers': {
    call: isTrivialWrapper,
    inputs: [
      '', '<button>Submit</button>', '<input />', '<div><span>hello</span></div>', '<p>   </p>', '<>a</b>', '<b', '<<b>', '<a><b', 'x<b>', '<p>1 < 2</p>', '<p>1 <2</p>', '<p>a</p> \n\u00a0', '<p>a</p><', '<p></ b></p>', '<p></></p>', '<p>a</>', '<p><b></p></b>', '<p></b</p>', '<é><É></é>', '<p\n>x</p\n>', '</b>', '<p></P x="</b>">',
    ].map((html): [string] => [html]),
  },
  'payload-paths': {
    call: (value: string) => [isValidSessionId(value), isCrossDrivePath(value)],
    inputs: [
      '550e8400-e29b-41d4-a716-446655440000', '550E8400-E29B-41D4-A716-44665544abcF', '', '../../../etc/passwd', '550e8400-e29b-41d4-a716', '550e84-e29b-41d4-a716-446655440000', '550e8400-e29b-41d4-a716-44665544000g', '550e8400-e29b-41d4-a716-446655440000\n', '550e8400ee29b-41d4-a716-446655440000', 'é0e8400-e29b-41d4-a716-446655440000',
      'D:\\some\\path', 'd:/some/path', 'D:', 'D:x', '1:\\x', '\\\\server\\share\\x', '\\x', '//server/x', '../captures/file.png', '/home/dev/file.png', 'é:\\x',
    ].map((value): [string] => [value]),
  },
  drawings: {
    call: describeDrawing,
    inputs: [
      [], [[]], [[{ x: 470, y: 280 }, { x: 250, y: 228 }], [], [{ x: 260, y: 240 }]], [[{ x: -0.4, y: -0.5 }]], [[], [{ x: 1.5, y: 2.5 }, { x: 0.4, y: 3.6 }]],
    ].map((strokes): [BrowserAnnotationStroke[]] => [strokes]),
  },
  'png-widths': {
    call: pngWidth,
    inputs: [
      '', 'abc123', png(1920), png(0), png(4_294_967_295), png(5, { length: 23 }), png(5, { chunk: 'IDAT' }), `${png(1920)}${'A'.repeat(100)}`, png(1920).replace(/=+$/, ''), ` ${png(1920)}`, png(1920).replaceAll('+', '-').replaceAll('/', '_'), `${png(1920).slice(0, 8)}=${png(1920).slice(8)}`, '!!!!',
    ].map((text): [string] => [text]),
  },
};
