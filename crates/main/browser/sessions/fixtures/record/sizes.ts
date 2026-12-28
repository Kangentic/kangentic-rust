// What slows a page, and the sums and sentences around its size. applyViewport itself asks Electron for its
// windows, so the port proves that against the cases of the original's own test.
import './without-builtins';
import type { WebContents } from 'electron';
import { attachDebugger, detachDebugger, type NetworkConditions, type RequestHoldRule } from '../../../../../../src/main/browser/cdp/cdp';
import type { GuestCaptureSurface, ViewportCaptureDescription } from '../../../../../../src/main/browser/cdp/screenshot';
import type { BrowserPaneEntry } from '../../../../../../src/main/browser/browser-pane-registry';
import { applyThrottle, clearThrottle, describeThrottle, NETWORK_PRESETS, resolveNetworkConditions, type ThrottleRequest } from '../../../../../../src/main/browser/throttle';
import { webContentsIdsWithThrottleForSession } from '../../../../../../src/main/browser/throttle-store';
// @ts-expect-error: the recorder exports every top-level name.
import { captureNoteFor, clampDimension, fillHeightFor, fitZoomFor, isWithin } from '../../../../../../src/main/browser/viewport-override';

const SLOW: NetworkConditions = { offline: false, latencyMs: 562.5, downloadBytesPerSecond: 180_000, uploadBytesPerSecond: 84_375 };
const requests: ThrottleRequest[] = [
  {}, { cpuSlowdown: 4 }, ...NETWORK_PRESETS.map((network) => ({ network })),
  { latencyMs: 40 }, { downloadKbps: 512 }, { uploadKbps: 33.3 }, { network: '3g', latencyMs: 0, uploadKbps: 0 }, { network: 'none', downloadKbps: 1000 }, { network: 'offline', latencyMs: 5 },
];

const hold = (urlContains: string, delayMs = 50): RequestHoldRule => ({ urlContains, delayMs });

interface Step { apply?: ThrottleRequest; clear?: true; refuse?: string[]; session?: string | null }

/** Each step's answer or error, and whose throttle the page has after it. */
async function throttleSteps(steps: Step[]): Promise<object[]> {
  let refused: string[] = [];
  const guest = {
    id: 1,
    isDestroyed: () => false,
    once: () => undefined,
    removeListener: () => undefined,
    debugger: {
      attach: () => undefined,
      detach: () => undefined,
      on: () => undefined,
      removeListener: () => undefined,
      sendCommand: async (method: string) => { if (refused.includes(method)) throw new Error('refused'); return {}; },
    },
  } as unknown as WebContents;
  attachDebugger(guest);
  const answers: object[] = [];
  for (const step of steps) {
    refused = step.refuse ?? [];
    const answer = await (step.clear ? clearThrottle(guest) : applyThrottle(guest, step.apply ?? {}, step.session ?? null))
      .then((outcome) => ({ outcome }), (error: Error) => ({ error: error.message }));
    answers.push({ ...answer, inForce: describeThrottle(guest), ownedBy: ['a', 'b'].filter((session) => webContentsIdsWithThrottleForSession(session).includes(1)) });
  }
  refused = [];
  await clearThrottle(guest);
  detachDebugger(guest);
  return answers;
}

const steps: Step[][] = [
  [{}, { clear: true }],
  ...NETWORK_PRESETS.map((network): Step[] => [{ apply: { network }, session: 'a' }]),
  [{ apply: { network: 'slow-4g' }, session: 'a' }, { apply: { latencyMs: 20 }, session: 'b' }, { session: 'a' }, { apply: { network: 'none' }, session: 'b' }],
  [{ apply: { downloadKbps: 1234.56, uploadKbps: 0.04 } }, { apply: { cpuSlowdown: 6 }, session: 'a' }, { apply: { cpuSlowdown: 1 }, session: 'a' }],
  [{ apply: { network: '3g', cpuSlowdown: 4, delays: [hold('board.json'), hold('*', 60_000)] }, session: 'a' }, { apply: { delays: [] }, session: 'a' }, { clear: true }],
  [{ apply: { network: 'offline', cpuSlowdown: 2 }, session: 'a', refuse: ['Network.emulateNetworkConditions'] }, { apply: { cpuSlowdown: 2 }, refuse: ['Emulation.setCPUThrottlingRate'] }],
  [{ apply: { network: 'slow-4g', delays: [hold('x')] }, session: 'a', refuse: ['Fetch.enable'] }, { clear: true, refuse: ['Network.emulateNetworkConditions'] }, { clear: true }],
];

const SIDES = [0, 1, 127.5, 128, 740, 1280.5, 8192, 9000];
const PANE = { width: 740, height: 749 };
const LAYOUTS = [[1920, 1080], [1900, 200], [600, 400], [600, 2000], [8192, 8192], [740, 749]].map(([width, height]) => ({ width, height }));

const capture = (pixelsPerCssPixel: number): ViewportCaptureDescription => ({ image: { width: 740, height: 416 }, pixelsPerCssPixel });
const surface = (changes: Partial<GuestCaptureSurface> = {}): GuestCaptureSurface => ({ widget: { width: 925, height: 936.25 }, widgetSource: 'reported', displayScale: 1, ...changes });
const reported = { widgetSize: PANE } as BrowserPaneEntry;
const unreported = { widgetSize: null } as BrowserPaneEntry;
type NoteInput = [ViewportCaptureDescription | null, GuestCaptureSurface | null, BrowserPaneEntry, number | null, number];

export default {
  'resolve-network-conditions': {
    call: (request: ThrottleRequest, current: NetworkConditions | null) => {
      const resolved = resolveNetworkConditions(request, current);
      return resolved === undefined ? 'keep' : resolved ?? 'lift';
    },
    inputs: [null, SLOW].flatMap((current) => requests.map((request) => [request, current] as [ThrottleRequest, NetworkConditions | null])),
  },
  'throttle-steps': { call: throttleSteps, inputs: steps.map((list) => [list] as [Step[]]) },
  'viewport-clamp': { call: clampDimension as (value: number) => number, inputs: SIDES.map((side) => [side] as [number]) },
  'viewport-fit-zoom': { call: fitZoomFor as (target: object, widget: object) => number, inputs: LAYOUTS.map((layout) => [layout, PANE] as [object, object]) },
  'viewport-fill-height': {
    call: fillHeightFor as (width: number, widget: object, zoom: number | null) => number,
    inputs: [600, 740, 1900, 8192].flatMap((width) => [null, 1, 0.5].map((zoom) => [width, PANE, zoom] as [number, object, number | null])),
  },
  'viewport-is-within': {
    call: isWithin as (size: object, target: object) => boolean,
    inputs: [[740, 749], [742, 747], [742.5, 749], [740, 746.9]].map(([width, height]) => [{ width, height }, PANE] as [object, object]),
  },
  'viewport-capture-note': {
    call: captureNoteFor as (...input: NoteInput) => string | null,
    inputs: [
      [null, surface(), reported, 2, 2], [capture(1), surface(), reported, null, 2], [capture(0.995), surface(), reported, 1, 1.005],
      [capture(0.385), surface(), reported, null, 0.385], [capture(0.385), surface(), unreported, null, 0.385], [capture(0.385), null, reported, null, 0.385],
      [capture(0.385), surface({ current: { width: 500.4, height: 600.5 } }), reported, 2, 2], [capture(1), surface(), reported, 2, 2.005], [capture(0.994), surface(), reported, 1, 1.1],
    ] as NoteInput[],
  },
};
