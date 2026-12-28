// What a screenshot decides without a frame: its texts, its files, and what it reads from the page.
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import type { CaptureHoldDiagnostics } from '../../../../../src/main/browser/cdp/cdp';
import { decodeImageDimensions, isCpuLimitedTimeout, ScreenshotNotComposited } from '../../../../../src/main/browser/cdp/cdp';
import {
  planCapture,
  type CapturePlan,
  type CaptureTarget,
  type GuestCaptureSurface,
  type PageCaptureState,
  type Size,
} from '../../../../../src/main/browser/cdp/capture-bounds';
import {
  asksForSameSize,
  captureNote,
  CaptureExceedsSurface,
  configureScreenshotProjectRoot,
  describeViewportCapture,
  persistShot,
  plannedPaneSize,
  unplannedCapture,
} from '../../../../../src/main/browser/cdp/screenshot';
import type { ReplyRule, Scenario, Step } from './scenario';

function png(width: number, height: number, length = 24): Buffer {
  const image = Buffer.alloc(Math.max(length, 24));
  image.writeUInt32BE(0x89504e47, 0);
  image.writeUInt32BE(width, 16);
  image.writeUInt32BE(height, 20);
  return image.subarray(0, length);
}

/** One JPEG segment: its marker, its length and what it holds. */
const segment = (marker: number, payload: number[]): number[] => [0xff, marker, 0, payload.length + 2, ...payload];
const frame = (marker: number, width: number, height: number): number[] =>
  segment(marker, [8, height >> 8, height & 255, width >> 8, width & 255, 1, 0, 0, 0]);
const jpeg = (...segments: number[][]): Buffer => Buffer.from([0xff, 0xd8, ...segments.flat()]);

const imageInputs: [string, Buffer][] = [
  ['png', png(1280, 720)],
  ['png', png(1, 1, 100)],
  ['png', png(4294967295, 65536)],
  ['png', png(1280, 720, 23)],
  ['png', png(1280, 720, 3)],
  ['png', Buffer.alloc(0)],
  ['png', Buffer.concat([Buffer.from([0xde, 0xad, 0xbe, 0xef]), Buffer.alloc(40)])],
  ['png', jpeg(frame(0xc0, 100, 100))],
  ['jpeg', png(1280, 720)],
  ['jpeg', Buffer.alloc(0)],
  ['jpeg', Buffer.from([0xff, 0xd8])],
  ['jpeg', Buffer.from([0xff, 0xd8, 0xff, 0xc0])],
  ['jpeg', jpeg(segment(0xe0, Array.from({ length: 14 }, () => 0)), frame(0xc0, 640, 480))],
  ['jpeg', jpeg(segment(0xe0, Array.from({ length: 20 }, () => 0)))],
  // The three markers in the range that start no frame.
  ['jpeg', jpeg(segment(0xc4, [1, 2, 3, 4, 5, 6, 7, 8]), segment(0xc8, [1, 2]), segment(0xcc, []), frame(0xc2, 200, 300))],
  ...[0xbf, 0xc0, 0xc1, 0xc3, 0xc5, 0xcf, 0xd0].map((marker): [string, Buffer] => ['jpeg', jpeg(frame(marker, 1920, 1080))]),
  // One byte short of what the loop asks for, and just enough.
  ['jpeg', jpeg(frame(0xc0, 1920, 1080)).subarray(0, 11)],
  ['jpeg', jpeg(frame(0xc0, 1920, 1080)).subarray(0, 12)],
  ['jpeg', jpeg([0x00, 0x01], frame(0xc0, 10, 10))],
  ['jpeg', jpeg(segment(0xe0, []), [0x00], frame(0xc0, 10, 10))],
];

const windows: Pick<CaptureHoldDiagnostics, 'hold' | 'hostState'>[] = [
  { hold: 'armed', hostState: 'visible' },
  { hold: 'armed', hostState: 'minimized' },
  { hold: 'skipped_hidden', hostState: 'hidden' },
  { hold: 'skipped_hidden', hostState: 'none' },
  { hold: 'no_host', hostState: 'none' },
];
const timeouts: CaptureHoldDiagnostics[] = [];
for (const window of windows) {
  for (const pageAnswered of ['yes', 'no', 'unknown'] as const) {
    for (const pageLoading of ['yes', 'no'] as const) {
      for (const documentCommits of ['none', 'restarted', 'over_cap'] as const) {
        for (const cpuSpeedLimit of ['50-74', '<50'] as const) {
          timeouts.push({ ...window, hostHold: 'settled', guestHold: 'none', cpuSpeedLimit, documentCommits, pageLoading, pageAnswered });
        }
      }
    }
  }
}

function timeoutText(diagnostics: CaptureHoldDiagnostics): object {
  const error = new ScreenshotNotComposited(diagnostics, { tail: null, seen: 0 });
  return { message: error.message, isCpuLimited: isCpuLimitedTimeout(diagnostics) };
}

/** In one order. The original builds a JPEG's the other way round, and every caller reads the two by name. */
function dimensionsOf(format: 'png' | 'jpeg', image: Buffer): Size | null {
  const found = decodeImageDimensions(format, image);
  return found && { width: found.width, height: found.height };
}

function refusal(image: Size, bound: Size): object {
  const { message, overshoot } = new CaptureExceedsSurface(image, bound, {
    target: 'viewport', clipped: true, emulation: 'on', widgetSource: 'reported', replan: 'none',
  });
  return { message, overshoot };
}

const BOUND = { width: 1000, height: 1000 };
const refusedImages: Size[] = [[1099, 1000], [1100, 1000], [1600, 1000], [3000, 1000], [3001, 1000], [1200, 3500]]
  .map(([width, height]) => ({ width, height }));

const pane = (width: number, height: number, displayScale = 1, current?: Size): GuestCaptureSurface =>
  ({ widget: { width, height }, widgetSource: 'reported', displayScale, ...(current ? { current } : {}) });
const pageOf = (over: Partial<PageCaptureState>): PageCaptureState => ({
  zoom: 1,
  devicePixelRatio: 1,
  viewport: { width: 740, height: 749 },
  scroll: { x: 0, y: 0 },
  content: { width: 1280, height: 3000 },
  emulated: false,
  ...over,
});
const FITTED = pageOf({ zoom: 0.4625, devicePixelRatio: 0.4625, viewport: { width: 1600, height: 1001 }, content: { width: 3894, height: 3001 }, emulated: true });
const HALF = pageOf({ zoom: 0.5, devicePixelRatio: 0.5, viewport: { width: 1480, height: 1498 }, content: { width: 1480, height: 6000 } });
const WIDE = pageOf({ viewport: { width: 1600, height: 1000 }, emulated: true });
const box = (width: number, height: number): CaptureTarget => ({ kind: 'element', box: { x: 0, y: 0, width, height } });
const VIEWPORT: CaptureTarget = { kind: 'viewport' };
const FULL_PAGE: CaptureTarget = { kind: 'fullPage' };

type NoteInput = [CaptureTarget, PageCaptureState, GuestCaptureSurface, number, [number, number]];
const noteInputs: NoteInput[] = [
  [VIEWPORT, FITTED, pane(740, 749), 1, [740, 463]],
  [VIEWPORT, FITTED, pane(740, 749), 0.5, [370, 232]],
  [VIEWPORT, WIDE, pane(740, 749), 1, [740, 462]],
  [VIEWPORT, pageOf({}), pane(740, 749), 1, [740, 749]],
  // A page the user zoomed out stays quiet.
  [VIEWPORT, pageOf({ zoom: 0.8, devicePixelRatio: 0.8, viewport: { width: 925, height: 936 } }), pane(740, 749), 1, [740, 749]],
  [VIEWPORT, pageOf({ devicePixelRatio: 0.995, emulated: true }), pane(740, 749), 1, [736, 745]],
  [VIEWPORT, pageOf({ devicePixelRatio: 0.99, emulated: true }), pane(740, 749), 1, [733, 742]],
  [FULL_PAGE, pageOf({}), pane(740, 749), 1, [320, 749]],
  [FULL_PAGE, pageOf({ content: { width: 740, height: 749 } }), pane(740, 749), 1, [740, 749]],
  [FULL_PAGE, pageOf({ content: { width: 740, height: 3219 } }), pane(2000, 2000), 1, [172, 749]],
  [FULL_PAGE, HALF, pane(2000, 2000), 1, [184, 747]],
  [FULL_PAGE, HALF, pane(2000, 748), 1, [184, 748]],
  [FULL_PAGE, pageOf({ content: { width: 1280.5, height: 2999.4 } }), pane(740.5, 748.6, 1.25), 1, [320, 749]],
  [FULL_PAGE, { ...HALF, zoom: 0 }, pane(2000, 2000), 1, [184, 747]],
  [box(2000, 3000), pageOf({}), pane(740, 749), 1, [499, 749]],
  [box(2000, 3000), pageOf({ devicePixelRatio: 1.005 }), pane(740, 749), 1, [499, 749]],
  [box(2000, 3000), pageOf({ devicePixelRatio: 1.25 }), pane(740, 749, 1.25), 1, [624, 936]],
  [box(2000, 3000), pageOf({ devicePixelRatio: 2.125 }), pane(740, 749, 2.125), 1, [1061, 1591]],
  [box(80, 40), pageOf({}), pane(740, 749), 1, [80, 40]],
  // Exactly an eighth of a pixel, which JavaScript rounds up.
  [box(5920, 100), pageOf({}), pane(740, 749), 1, [740, 13]],
  [box(400, 2000), WIDE, pane(2000, 2000, 1, { width: 740, height: 749 }), 1, [149, 749]],
  [box(400, 3000), WIDE, pane(2000, 2000, 1, { width: 740, height: 2400 }), 1, [267, 2000]],
];

const clip = (over: Partial<NonNullable<CapturePlan['clip']>>): CapturePlan => ({
  clip: { x: 0, y: 0, width: 100, height: 50, scale: 1, ...over },
  captureBeyondViewport: false,
  pixelsPerCssPixel: 1,
  limitedByPane: false,
});
const clipless: CapturePlan = { ...clip({}), clip: null };

const attach: Step = { call: 'attachDebugger' };
const reading = (value: unknown, over: Partial<ReplyRule> = {}): ReplyRule =>
  ({ on: 'Runtime.evaluate', value: { result: { value: value as ReplyRule['value'] } }, ...over });
const FULL_READING = { width: 740, height: 749, devicePixelRatio: 1, scrollX: 3, scrollY: 40.5, contentWidth: 740, contentHeight: 3219 };
const read = (replies: ReplyRule[], zoom?: number): Scenario => ({ replies, zoom, steps: [attach, { call: 'readPageCaptureState' }, { advance: 10 }] });
const override: Step = { call: 'setDeviceMetrics', args: [{ width: 740, height: 463, deviceScaleFactor: 0 }] };

export const pageStates: Scenario[] = [
  read([reading(FULL_READING)]),
  read([reading(FULL_READING)], 0.4625),
  read([reading(FULL_READING)], 0),
  { replies: [reading(FULL_READING)], steps: [attach, override, { call: 'readPageCaptureState' }] },
  read([reading({ width: 1280, height: 720, devicePixelRatio: 1 })]),
  read([reading({ ...FULL_READING, scrollX: null, scrollY: '4', contentWidth: 500, contentHeight: 400 })]),
  read([reading({ ...FULL_READING, width: null })]),
  read([reading({ ...FULL_READING, height: '749' })]),
  read([reading({ width: 1, height: 1 })]),
  read([reading(null)]),
  read([]),
  read([{ on: 'Runtime.evaluate', refuse: 'gone' }]),
  read([{ on: 'Runtime.evaluate', value: { result: {}, exceptionDetails: { text: 'Uncaught' } } }]),
  // A page that has its zoom, and one that is no pane, are read once.
  ...[false, true].map((isLimited): Scenario => ({
    replies: [reading(FULL_READING)],
    steps: [attach, { call: 'settledPageState', args: [pane(740, 749) as never, isLimited] }, { advance: 50 }],
  })),
  { replies: [reading({ ...FULL_READING, devicePixelRatio: 3 })], steps: [attach, { call: 'settledPageState', args: [null, true] }, { advance: 50 }] },
  { replies: [reading(null)], steps: [attach, { call: 'settledPageState', args: [pane(740, 749) as never, true] }, { advance: 50 }] },
  { replies: [reading(FULL_READING, { never: true })], steps: [attach, { call: 'settledPageState', args: [null, true] }, { advance: 5100 }] },
  { replies: [reading(FULL_READING, { afterMs: 5200 })], steps: [attach, { call: 'settledPageState', args: [null, false] }, { advance: 5300 }] },
  { replies: [reading(FULL_READING, { afterMs: 20 })], steps: [attach, { call: 'describeViewportCapture', args: [pane(740, 749) as never] }, { advance: 50 }] },
  { replies: [reading(null)], steps: [attach, { call: 'describeViewportCapture', args: [null] }] },
  // It has no limit of its own, so a slow page is waited for.
  { replies: [reading(FULL_READING, { afterMs: 5200 })], steps: [attach, { call: 'describeViewportCapture', args: [pane(740, 749) as never] }, { advance: 5300 }] },
];

function savedShot(root: string, format: 'png' | 'jpeg'): string | null {
  configureScreenshotProjectRoot(() => root);
  return persistShot(Buffer.from('image'), format)?.filePath.replaceAll('\\', '/') ?? null;
}

/** Three files past the cap, named so the oldest come first, and a neighbour that is not a screenshot's. */
const crowded = (root: string): Record<string, string> => ({
  ...Object.fromEntries(Array.from({ length: 103 }, (_, index) => [`${root}/.kangentic/devtools-shots/${String(index).padStart(3, '0')}.png`, 'old'])),
  [`${root}/.kangentic/config.json`]: '{}',
});
const saving = {
  call: savedShot,
  inputs: [['C:\\Users\\dev\\my app', 'png'], ['C:/Users/dev/app', 'jpeg']],
  files: (root: string) => crowded(root.replaceAll('\\', '/')),
  platform: 'win32',
};

/** Its path as written, separators and all. */
function savedPath(root: string): string | null {
  configureScreenshotProjectRoot(() => root);
  return persistShot(Buffer.from('image'), 'png')?.filePath ?? null;
}

const odd = ' b#?%[]^|~{}"<>`é😀;@&=+$,!()*\'x.png';

export const captureRecordings = {
  'image-dimensions': { call: dimensionsOf, inputs: imageInputs },
  'screenshot-timeout': { call: timeoutText, inputs: timeouts.map((diagnostics) => [diagnostics]) },
  'capture-refusal': {
    call: refusal,
    inputs: [...refusedImages.map((image) => [image, BOUND]), [{ width: 1600, height: 1001 }, { width: 740, height: 749 }]],
  },
  'capture-note': {
    call: (...[target, state, surface, densityScale, [width, height]]: NoteInput): object => ({
      pane: plannedPaneSize(surface, state),
      note: captureNote(target, planCapture(state, target, surface, { densityScale }), state, surface, { width, height }),
    }),
    inputs: noteInputs,
  },
  'unplanned-capture': {
    call: unplannedCapture,
    inputs: [VIEWPORT, FULL_PAGE, box(80, 40.5)].flatMap((target) => [[target, 1, 2], [target, 0.6, 1.5]]),
  },
  'asks-for-same-size': {
    call: asksForSameSize,
    inputs: [
      [clip({}), clip({ x: 5, y: 300 })],
      [clip({}), clip({ width: 101 })],
      [clip({}), clip({ height: 51 })],
      [clip({}), clip({ scale: 0.5 })],
      [clipless, clipless],
      [clipless, clip({})],
      [clip({}), clipless],
    ],
  },
  'viewport-capture': {
    call: (state: PageCaptureState, surface: GuestCaptureSurface | null) => describeViewportCapture(null as never, surface, state),
    inputs: [
      [pageOf({}), pane(740, 749)],
      [pageOf({}), null],
      [FITTED, pane(740, 749)],
      [WIDE, pane(740, 749)],
      [WIDE, null],
      [pageOf({ devicePixelRatio: 1.5, viewport: { width: 1000, height: 700 }, emulated: true }), pane(740, 749)],
    ],
  },
  'save-shot': { ...saving, now: '2026-01-02T00:00:00.000Z' },
  'save-shot-a-day-later': { ...saving, now: '2026-01-02T00:00:00.001Z' },
  // A root given on the command line is taken as it was typed.
  'save-shot-odd-root': {
    call: savedPath,
    inputs: [['C:\\Users\\dev\\x\\..\\my app'], ['C:/Users/dev/./app/'], ['C:\\..\\dev'], ['//server/share/p'], ['//server/share/../p']],
    files: (root: string) => crowded(path.win32.normalize(`${root}/x/..`).replaceAll('\\', '/')),
    platform: 'win32',
    now: '2026-01-02T00:00:00.000Z',
  },
  // What the original calls on the path it saved to. Node writes one form per system.
  'file-url': {
    call: (path: string, windows: boolean): string => pathToFileURL(path, { windows }).toString(),
    inputs: [
      [`C:\\a${odd}`, true],
      ['C:/a/b', true],
      ['\\\\Server\\Share\\a b', true],
      ['\\\\wsl$\\Ubuntu\\x', true],
      [`/tmp/a${odd}`, false],
      ['/tmp/a\\b\n\t', false],
    ],
  },
};
