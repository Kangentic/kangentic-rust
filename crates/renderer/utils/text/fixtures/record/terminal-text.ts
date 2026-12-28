// The helpers of a terminal that answer from what they are given, and its clipboard.
import { electronAPI, settle } from './page';
import type { PastedImageCapability } from '../../../../../../src/shared/types';
import { useAgentDriveStore } from '../../../../../../src/renderer/stores/agent-drive-store';
import { useToastStore } from '../../../../../../src/renderer/stores/toast-store';
import * as queue from '../../../../../../src/renderer/utils/incoming-write-queue';
import { monoFontFamily } from '../../../../../../src/renderer/utils/mono-font-family';
import * as clipboard from '../../../../../../src/renderer/utils/terminal-clipboard';
import * as find from '../../../../../../src/renderer/utils/terminal-find';
import { terminalFontMoved } from '../../../../../../src/renderer/utils/terminal-font-apply';
import * as fontSize from '../../../../../../src/renderer/utils/terminal-font-size';
import * as collapse from '../../../../../../src/renderer/utils/terminal-force-collapse';
import * as initQueue from '../../../../../../src/renderer/utils/terminal-init-queue';
import * as layout from '../../../../../../src/renderer/utils/terminal-layout-transition';
import { swallowXtversionQuery, TERMINAL_VT_EXTENSIONS } from '../../../../../../src/renderer/utils/terminal-query-replies';
import * as repaint from '../../../../../../src/renderer/utils/terminal-repaint-wait';
import { computeOccludedWindowIds, planTerminalVisibility, type TerminalVisibilityInput } from '../../../../../../src/renderer/utils/terminal-visibility';
import * as webgl from '../../../../../../src/renderer/utils/terminal-webgl';
import { bodyFontFamily, measureTextWidth } from '../../../../../../src/renderer/utils/text-measure';
import { armScrollLatencyProbe, noteScrollLatencyParsed, noteScrollLatencyStage, readScrollLatencyProbe } from '../../../../../../src/renderer/utils/scroll-latency-probe';
import { randomTexts, seeded } from './random';

const random = seeded(91);
const base64 = (text: string) => Buffer.from(text, 'utf8').toString('base64');

interface Copying {
  selection: string;
  isPointerOver: boolean;
  text: string | null;
  image: string | null | 'fails';
  copy: { path: string; shellName: string } | null;
  canWrite: boolean;
  shellName?: string;
  sessionId?: string;
  releasesEscape: boolean;
  capability?: PastedImageCapability;
}
interface KeyPress { type: string; key: string; ctrlKey: boolean; metaKey: boolean; altKey: boolean; shiftKey: boolean }
/** A terminal's keys and the sequence a program copies with. */
async function driveClipboard(setup: Copying, presses: KeyPress[], sequences: string[]) {
  const log: string[] = [];
  let reads = 0;
  let onKey: (event: unknown) => boolean = () => true;
  let onSequence: (data: string) => boolean = () => false;
  const terminal = {
    cols: 10,
    getSelection: () => setup.selection,
    hasSelection: () => setup.selection !== '',
    paste: (text: string) => { log.push(`paste ${text}`); },
    parser: { registerOscHandler: (_id: number, handler: typeof onSequence) => { onSequence = handler; } },
    attachCustomKeyEventHandler: (handler: typeof onKey) => { onKey = handler; },
  };
  const element = { matches: () => setup.isPointerOver, querySelector: () => null, addEventListener: () => {} };
  electronAPI.clipboard = {
    writeText: async (text: string) => { log.push(`copy ${text}`); },
    readImage: async () => { if (setup.image === 'fails') throw new Error('no image'); return setup.image; },
  };
  electronAPI.sessions = {
    copyFileToHost: async () => setup.copy,
    notifyUserInterrupt: async (id: string) => { log.push(`notify ${id}`); },
  };
  Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { readText: async () => { reads += 1; if (setup.text === null) throw new Error('not allowed'); return setup.text; } } });
  useAgentDriveStore.setState({ noteUserInterrupt: (id: string) => { log.push(`note ${id}`); } });
  useToastStore.setState({ toasts: [] });
  clipboard.enableTerminalClipboard(
    terminal as never, element as never, setup.canWrite ? (data) => { log.push(`write ${JSON.stringify(data)}`); } : undefined,
    setup.shellName, setup.sessionId, setup.releasesEscape, () => setup.capability,
  );
  const answers = [];
  for (const press of presses) {
    let stopped = false;
    const toTerminal = onKey({ ...press, stopPropagation: () => { stopped = true; } });
    // Before anything it waits for goes on.
    const readsSoFar = reads;
    await settle();
    answers.push({ toTerminal, stopPropagation: stopped, readsSoFar, log: log.splice(0) });
  }
  sequences.forEach(onSequence);
  await settle();
  return { answers, copied: log };
}
const press = (key: string, held = '', type = 'keydown'): KeyPress => ({
  type, key, ctrlKey: held.includes('c'), metaKey: held.includes('m'), altKey: held.includes('a'), shiftKey: held.includes('s'),
});
const presses = [
  press('c', 'c'), press('c', 'm'), press('C', 'cs'), press('C', 'ms'), press('c', 'cs'), press('c', 'cm'), press('c', 'ca'), press('C', 'c'), press('c'), press('c', 'c', 'keyup'),
  press('v', 'c'), press('v', 'm'), press('V', 'cs'), press('V', 'c'), press('v'), press('Enter', 'c'), press('Enter', 'm'), press('Enter', 'cs'), press('Enter'), press('Escape'), press('Escape', 'c'), press('Escape', '', 'keyup'), press('x'),
];
const plain: Copying = { selection: '', isPointerOver: true, text: 'pasted', image: null, copy: null, canWrite: true, shellName: 'bash', sessionId: 'session-1', releasesEscape: false };
const image = { ...plain, text: '', image: 'C:\\Users\\dev\\my shot.png' };
const setups: Copying[] = [
  plain, { ...plain, selection: 'some text \nmore' }, { ...plain, selection: '   ' }, { ...plain, sessionId: undefined }, { ...plain, sessionId: '', canWrite: false }, { ...plain, releasesEscape: true }, { ...plain, releasesEscape: true, isPointerOver: false },
  image, { ...image, text: null }, { ...image, canWrite: false }, { ...image, image: null }, { ...image, image: '' }, { ...image, image: 'fails' }, { ...image, copy: { path: '/srv/shot.png', shellName: 'zsh' } }, { ...image, shellName: undefined }, { ...image, shellName: 'powershell' },
  { ...image, capability: { pastedImageNativeExtensions: ['.png'], pastedImageReferenceTemplate: '@{path}' } }, { ...image, capability: { pastedImageNativeExtensions: ['.jpg'], pastedImageReferenceTemplate: '@{path}' } },
];

const payloads = [
  `c;${base64('hello')}`, `;${base64('é日本\u{1f680}')}`, 'c;', 'c;?', 'c', '', `c;${base64('a;b')}`, 'c;aGVsbG8', 'c;aGVs\n bG8=\t', 'c;aGVsbG8==', 'c;aGVsbG8===', 'c;aGVsbG9=', 'c;=', 'c;====', 'c;a', 'c;aa', 'c;aa=', 'c;aa==', 'c;ab==', 'c;aGVs=bG8', 'c;aGVsbG8_', 'c;aGVsbG8-', 'c;é',
  'c;//79', 'c;77u/', 'c;77u/aGk=', 'c;77u/77u/aGk=', 'c;gICA', 'c;AAAA', 'c;c;aGk=', 'c; ', 'c;aGk\u00a0=', 'c;aGk=\x0b', 'c;aGk=\x0c',
];
const sequencePieces = ['\x1b]52;', '\x1b]52;c;', 'aGk=', '\x07', '\x1b\\', '\x1b', '\u009c', '\n', 'text', '\x1b[31m', '\x1b]0;title\x07', '\x1b]52', '\u{1f680}'];
const colors = ['#d9b83f', '#0C0c0C', ' #ffffff ', '#fff', 'red', '', '#12345g', '#000000', '\ufeff#102030', '#1234567', 'rgb(1, 2, 3)'];

interface FindTheme { warning: string; background: string | null }
function decorationsOf({ warning, background }: FindTheme, direction: 'older' | 'newer') {
  Object.assign(globalThis, { document: { documentElement: {} }, getComputedStyle: () => ({ getPropertyValue: () => warning }) });
  const calls: unknown[] = [];
  const search = { findPrevious: (query: string, options: unknown) => calls.push(['older', query, options]), findNext: (query: string, options: unknown) => calls.push(['newer', query, options]) };
  find.runTerminalFind({ options: { theme: background === null ? undefined : { background } } } as never, search as never, 'word', direction);
  delete (globalThis as Record<string, unknown>).document;
  return calls;
}

const plans = Array.from({ length: 300 }, (): [TerminalVisibilityInput] => [{
  boardLayerParked: random.below(4) === 0,
  windows: Array.from({ length: random.below(7) }, (_unused, index) => ({
    windowId: `window-${index}`,
    sessionId: random.below(6) === 0 ? null : `session-${random.below(6)}`,
    hasTerminal: random.below(5) > 0,
    state: random.pick(['normal', 'normal', 'maximized', 'snapped'] as never[]),
    zIndex: random.below(6),
    orderIndex: random.below(6),
    layer: random.pick(['board', 'command'] as const),
  })),
  panelSessionId: random.below(2) === 0 ? null : `session-${random.below(6)}`,
  webglBudget: random.below(5),
}]);

// The recorder also shows names the original keeps to itself. What they do is in the other recordings.
const hidden = ['ACTIVE_MATCH_FILL', 'FALLBACK_BACKGROUND', 'FALLBACK_HIGHLIGHT', 'MATCH_FILL', 'SETTLED_FRAMES', 'SYNCHRONIZED_UPDATE_END'];
const upperCase = (modules: object[]) => Object.fromEntries(modules.flatMap((module) => Object.entries(module))
  .filter(([name, value]) => /^[A-Z0-9_]+$/.test(name) && typeof value !== 'object' && !hidden.includes(name)).sort(([left], [right]) => (left < right ? -1 : 1)));

export default {
  'osc52-payload': { call: clipboard.decodeOsc52Payload, inputs: payloads.map((data) => [data]) },
  'osc52-too-long': { call: (length: number) => clipboard.decodeOsc52Payload(`c;${'YWFh'.repeat(length / 4)}`)?.length ?? null, inputs: [[1024 * 1024], [1024 * 1024 + 4]] },
  'osc52-stripped': { call: clipboard.stripOsc52Sequences, inputs: randomTexts(92, 400, 12, ({ pick }) => pick(sequencePieces)).map((text) => [text]) },
  'clean-selection': {
    call: clipboard.cleanSelection,
    inputs: randomTexts(93, 200, 10, ({ pick }) => pick(['\n', '\n', ' ', '  ', 'abcde', 'abcdefghij', '\u{1f680}', '\ufeff', '\u0085', '\t', 'x'])).flatMap((text) => [[text, 5], [text, 10]]).concat([['', 10], ['', 0], ['a\nb', 0]]),
  },
  'paste-dropped': {
    call: (items: string[], pastes: number) => {
      const pasted: string[] = [];
      const done = clipboard.pasteDroppedItems(items, (text) => { pasted.push(text); return pasted.length <= pastes; });
      return { pasted, done };
    },
    inputs: [[], ['a'], ['a', 'b', 'c']].flatMap((items) => [0, 1, 5].map((pastes) => [items, pastes])),
  },
  'terminal-clipboard': { call: driveClipboard, inputs: setups.map((setup, index) => [setup, presses, index === 0 ? payloads : []]) },
  'find-summary': { call: find.summarizeFindResults, inputs: [[-1, 0], [0, 1], [0, 5], [4, 5], [-1, 5], [3, 1000], [-1, 1000], [-1, 1200], [998, 999]].map(([resultIndex, resultCount]) => [{ resultIndex, resultCount }, 1000]) },
  'blend-hex': { call: find.blendToOpaqueHex, inputs: colors.flatMap((color) => colors.flatMap((background) => [0, 0.35, 0.5, 0.55, 1].map((amount) => [color, background, amount]))) },
  'find-decorations': {
    call: decorationsOf,
    inputs: colors.flatMap((warning) => [null, ...colors].map((background, index) => [{ warning, background }, index % 2 === 0 ? 'older' : 'newer'])),
  },
  'find-reach': {
    call: (type: string | null, baseY: number, cursorY: number) => find.readTerminalReach(type === null ? null : { buffer: { active: { type, baseY, cursorY } } } as never),
    inputs: [[null, 0, 0], ['normal', 0, 0], ['normal', 1200, 39], ['alternate', 0, 12]],
  },
  'font-moved': {
    call: terminalFontMoved,
    inputs: [null, { family: 'Mono', size: 14 }].flatMap((previous) => ['Mono', 'mono'].flatMap((family) => [14, 14.5].map((size) => [previous, family, size]))),
  },
  'font-size': {
    call: (platform: string, configured: number | null | undefined) => {
      const before = electronAPI.platform;
      electronAPI.platform = platform;
      const answer = [fontSize.resolveTerminalFontSize(configured), fontSize.resolveTerminalLineHeight(configured)];
      electronAPI.platform = before;
      return answer;
    },
    inputs: ['win32', 'darwin', 'linux'].flatMap((platform) => [null, 0, -3, 0.5, 0.99, 1, 1.2, 7.9, 8, 14, 32, 200].map((size) => [platform, size])),
  },
  'force-collapse': {
    call: (input: Parameters<typeof collapse.resolveTerminalForceCollapse>[0]) => {
      const reason = collapse.resolveTerminalForceCollapse(input);
      return { reason, detached: collapse.isEveryPanelSessionDetached(input), noHeight: collapse.forceCollapseTakesNoHeight(reason), collapsed: collapse.shouldForceCollapseTerminal(input) };
    },
    inputs: [[0, 0], [2, 0], [2, 1], [0, 1]].flatMap(([activeSessionCount, visibleSessionCount]) => [null, 'p1', 'p2'].flatMap((pendingDetailWindowsProjectId) =>
      [null, 'p1'].map((currentProjectId) => [{ activeSessionCount, visibleSessionCount, pendingDetailWindowsProjectId, currentProjectId }]))),
  },
  'query-replies': {
    call: () => {
      let handled: unknown;
      swallowXtversionQuery({ parser: { registerCsiHandler: (id, callback) => { handled = { id, swallowed: callback([]) }; return { dispose: () => {} }; } } });
      return { extensions: TERMINAL_VT_EXTENSIONS, handled };
    },
    inputs: [[]],
  },
  'terminal-visibility': { call: (input: TerminalVisibilityInput) => ({ occluded: [...computeOccludedWindowIds(input.windows)], plan: planTerminalVisibility(input) }), inputs: plans },
  'repaint-settles': {
    call: repaint.msUntilRepaintSettles,
    inputs: [0, 100, 189, 190, 230, 499, 500, 700].flatMap((now) => [0, 60, 170, 480].flatMap((lastOutputAt) => [null, 95, 130, 490].map((frameAt) => [1000 + now, 1000, 900 + lastOutputAt, frameAt === null ? null : 1000 + frameAt]))),
  },
  'agent-finished-frame': { call: repaint.isAgentFinishedFrame, inputs: ['', 'x\x1b[?2026ly', '\x1b[?2026h'].flatMap((data) => [89.9, 90].map((since) => [data, since])) },
  'terminal-constants': { call: () => upperCase([find, fontSize, initQueue, layout, queue, repaint, webgl]), inputs: [[]] },
  'webgl-retry-delays': { call: () => (webgl as unknown as { DEFAULT_RETRY_DELAYS_MS: number[] }).DEFAULT_RETRY_DELAYS_MS, inputs: [[]] },
  'mono-font-family': {
    call: (value: string) => {
      Object.assign(globalThis, { document: { documentElement: {} }, getComputedStyle: () => ({ getPropertyValue: () => value }) });
      const family = monoFontFamily();
      delete (globalThis as Record<string, unknown>).document;
      return family;
    },
    inputs: ['', '  ', ' "Fira Code", monospace ', 'Mono', '\ufeff'].map((value) => [value]),
  },
  'text-measure': {
    call: (family: string | null, canDraw: boolean, text: string, spacing: number) => {
      // The original keeps its canvas once it has one, so the case that cannot draw comes first.
      const canvas = { getContext: () => (canDraw ? { font: '', measureText: (measured: string) => ({ width: [...measured].length * 6.5 }) } : null) };
      Object.assign(globalThis, { document: { body: family === null ? null : {}, createElement: () => canvas }, getComputedStyle: () => ({ fontFamily: family }) });
      const answer = [bodyFontFamily(), measureTextWidth(text, '600 11px sans-serif', spacing)];
      delete (globalThis as Record<string, unknown>).document;
      return answer;
    },
    inputs: [[null, false, 'abc', 1], ['', true, 'abc', 0], ['Segoe UI', true, 'abc', 0.5], ['Segoe UI', true, '\u{1f680}a', 0.5], ['Segoe UI', true, '', 2]],
  },
  'scroll-probe-off': {
    call: () => {
      const armed = armScrollLatencyProbe(1000);
      noteScrollLatencyStage('session-1', 'send', { chars: 1 });
      noteScrollLatencyParsed('session-1', 5);
      const { armedAt, armedUntil, events, droppedEvents } = readScrollLatencyProbe();
      return { armed, armedAt, armedUntil, events, droppedEvents };
    },
    inputs: [[]],
  },
};
