import { mock } from 'node:test';
import type { WebContents } from 'electron';
import {
  AmbiguousSelectorError,
  ambiguousSelectorDetail,
  parseSelectorCandidates,
  type SelectorCandidate,
} from '../../../../../src/main/browser/cdp/ambiguous-selector';
import {
  currentPaneDip,
  currentPanePixelBound,
  pageHasZoom,
  planCapture,
  plannedPixelBound,
  surfacePixelBound,
  type CaptureTarget,
  type GuestCaptureSurface,
  type PageCaptureState,
  type Size,
} from '../../../../../src/main/browser/cdp/capture-bounds';
import { assertMayActOnPage, runWithDriveTier } from '../../../../../src/main/browser/cdp/drive-tier-context';
import { chordKeyIdentity, parseKeyCombo } from '../../../../../src/main/browser/cdp/key-combo';
import { keyboardFocusIsInHost, KeyboardFocusNotInGuestError } from '../../../../../src/main/browser/cdp/keyboard-focus';
import { answeredBefore, answerOrNullBefore, pageReadDeadline } from '../../../../../src/main/browser/cdp/page-read';
import {
  buildActionableMatchesExpression,
  buildSelectorAllExpression,
  buildSelectorExpression,
  fetchPatternForSubstring,
  parseSelectorSpec,
} from '../../../../../src/main/browser/cdp/cdp';
import { captureRecordings, pageStates } from './capture-cases';
import * as element from './element-scenarios';
import { play, type Scenario } from './scenario';
import * as session from './session-scenarios';

const candidate = (over: Record<string, unknown>): Record<string, unknown> => ({
  index: 0,
  tag: 'button',
  text: 'Save',
  id: null,
  role: null,
  ariaLabel: null,
  name: null,
  inDialog: false,
  topmost: true,
  box: { x: 10, y: 20.5, width: 80, height: 30 },
  selector: '#save',
  ...over,
});

const candidateInputs: unknown[][] = [
  [undefined],
  [null],
  ['text'],
  [{ 0: candidate({}) }],
  [[]],
  [[candidate({}), candidate({ index: 1, id: 'two', role: 'button', ariaLabel: 'Save all', name: 'save', inDialog: true, topmost: null })]],
  [[null, [], 'x', 7, candidate({ selector: 5 }), candidate({ selector: '#six' })]],
  [Array.from({ length: 8 }, (_, index) => candidate({ index, selector: `#match-${index}` }))],
  [[candidate({ text: 'a'.repeat(201), tag: 'b'.repeat(200), ariaLabel: 'é'.repeat(300) })]],
  [[candidate({ text: `${'a'.repeat(199)}😀tail`, name: `${'a'.repeat(198)}😀tail` })]],
  [[candidate({ selector: 's'.repeat(2000) }), candidate({ selector: 's'.repeat(2001) }), candidate({ selector: '😀'.repeat(1000) }), candidate({ selector: '😀'.repeat(1001) })]],
  [[candidate({ index: '1', tag: 4, text: null, id: 4, role: {}, ariaLabel: [], name: false, inDialog: 'true', topmost: 'yes', box: [1, 2] })]],
  [[candidate({ inDialog: 1, topmost: 0, box: { x: '1', y: null, width: 5, height: -2.5 } })]],
  [[candidate({ box: null }), candidate({ box: undefined, index: undefined }), candidate({ selector: '' })]],
];

const refusal = (selector: string, total: number, candidates: SelectorCandidate[]): object => {
  const error = new AmbiguousSelectorError(selector, total, candidates);
  return { message: error.message, detail: ambiguousSelectorDetail(error) };
};

const combos = [
  'Enter', 'Escape', 'Tab', 'Backspace', 'ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight', 'Space',
  'PageUp', 'PageDown', 'End', 'Home', 'Delete', 'a', 'A', '1', '`', 'é', '😀', ' ', '', '+', 'Ctrl++',
  'Ctrl+a', 'Ctrl+Shift+P', 'Meta+Enter', 'Cmd+s', 'Cmd+Meta+s', 'Alt+Ctrl+Meta+Shift+Delete', ' Ctrl + v ',
  '\u{FEFF}Ctrl\u{FEFF}+\u{A0}v', '\u{85}a', 'ctrl+a', 'Control+a', 'toString+a', 'constructor', 'hasOwnProperty',
  'ArrowDown ArrowDown', 'enter', 'F5', 'Ctrl+', '+a', 'Shift+(', 'Ctrl+😀', 'Shift+Shift+a',
];

const characters = [
  ...'abzAZ059`-=[]\\;\',./()!@#$%^&*_+{}|:"<>?~ é',
  'ß', 'ı', 'ſ', 'ÿ', 'İ', '٣', '中', '', 'ab', '😀', '\n', 'toString',
];

type HostFixture = {
  destroyed?: boolean;
  /** Ids from the focused frame up to the root. */
  focused?: number[] | null;
  mainFrame: number;
  throws?: boolean;
} | null;

function focusReading(host: HostFixture): boolean {
  const frames = host?.focused?.map((frameTreeNodeId): { frameTreeNodeId: number; parent: unknown } => ({ frameTreeNodeId, parent: null })) ?? [];
  frames.forEach((frame, index) => { frame.parent = frames[index + 1] ?? null; });
  const hostWebContents = host && {
    isDestroyed: () => host.destroyed ?? false,
    get focusedFrame() {
      if (host.throws) throw new Error('gone');
      return frames[0] ?? null;
    },
    mainFrame: { frameTreeNodeId: host.mainFrame },
  };
  return keyboardFocusIsInHost({ hostWebContents } as unknown as WebContents);
}

const PANES: Size[] = [{ width: 740, height: 749 }, { width: 400.4, height: 600.6 }, { width: 1200, height: 800 }];
const TARGETS: CaptureTarget[] = [
  { kind: 'viewport' },
  { kind: 'fullPage' },
  { kind: 'element', box: { x: 54, y: 304, width: 392, height: 1992 } },
  { kind: 'element', box: { x: 612, y: 412, width: 296, height: 156 } },
  { kind: 'element', box: { x: -10, y: 10, width: 0, height: 0.4 } },
];
const content = { width: 3893, height: 3000 };

function surfaceOf(widget: Size, displayScale: number, current?: Size): GuestCaptureSurface {
  return { widget, widgetSource: 'reported', displayScale, ...(current ? { current } : {}) };
}

function plainPage(pane: Size, displayScale: number, zoom: number, scrollY = 0): PageCaptureState {
  return {
    zoom,
    devicePixelRatio: displayScale * zoom,
    viewport: { width: Math.round(pane.width / zoom), height: Math.round(pane.height / zoom) },
    scroll: { x: 0, y: scrollY },
    content,
    emulated: false,
  };
}

function emulatedPage(override: Size, ratio: number, zoom: number, scrollY = 0): PageCaptureState {
  return {
    zoom,
    devicePixelRatio: ratio,
    viewport: { width: Math.round(override.width / zoom), height: Math.round(override.height / zoom) },
    scroll: { x: 0, y: scrollY },
    content,
    emulated: true,
  };
}

const planInputs: Parameters<typeof planCapture>[] = [];
const boundInputs: [GuestCaptureSurface, PageCaptureState][] = [];
for (const pane of PANES) {
  for (const displayScale of [1, 1.25, 2]) {
    const states = [
      plainPage(pane, displayScale, 1),
      plainPage(pane, displayScale, 0.8, 500),
      emulatedPage({ width: 740, height: 463 }, displayScale * 0.4625, 0.4625),
      emulatedPage({ width: 1600, height: 1000 }, 2, 1, 300),
    ];
    const surfaces = [
      surfaceOf(pane, displayScale),
      surfaceOf({ width: 2000, height: 2000 }, displayScale),
      surfaceOf({ width: 2000, height: 2000 }, displayScale, { width: pane.width, height: 2400 }),
    ];
    for (const state of states) {
      for (const surface of surfaces) {
        boundInputs.push([surface, state]);
        for (const target of TARGETS) planInputs.push([state, target, surface]);
      }
    }
  }
}
const page = plainPage(PANES[0], 1, 1);
for (const target of TARGETS) {
  planInputs.push([page, target, null], [page, target, null, { densityScale: 0.8 }]);
  for (const densityScale of [0.6, 3, 0, -1, Number.NaN, Number.POSITIVE_INFINITY]) {
    planInputs.push([page, target, surfaceOf(PANES[0], 1), { densityScale }]);
  }
}
// Numbers a broken page or a pane with no size can report.
const strange: [GuestCaptureSurface, PageCaptureState][] = [
  [surfaceOf({ width: 0, height: 0 }, 1), page],
  [surfaceOf({ width: Number.NaN, height: 500 }, 1), page],
  [surfaceOf(PANES[0], Number.NaN), page],
  [surfaceOf(PANES[0], 1), { ...page, zoom: 0, devicePixelRatio: -1 }],
  [surfaceOf(PANES[0], 1), { ...page, zoom: Number.NaN, devicePixelRatio: Number.POSITIVE_INFINITY }],
  [surfaceOf({ width: 2000, height: 2000 }, 1), { ...page, viewport: { width: 0, height: -5 } }],
  [surfaceOf({ width: 2000, height: 2000 }, 1), { ...page, viewport: { width: 0.5, height: 1 } }],
  [surfaceOf({ width: 2000, height: 2000 }, 1), { ...page, viewport: { width: Number.NaN, height: 749 } }],
  [surfaceOf({ width: 2000, height: 2000 }, 1, { width: 0, height: 0.5 }), page],
  [surfaceOf({ width: 2000, height: 2000 }, 1, { width: Number.NaN, height: Number.POSITIVE_INFINITY }), page],
  [surfaceOf({ width: 744, height: 753 }, 1), page],
  [surfaceOf({ width: 743, height: 752 }, 1), page],
  [surfaceOf(PANES[0], 1), { ...page, content: { width: 0, height: 0 } }],
];
for (const [surface, state] of strange) {
  boundInputs.push([surface, state]);
  for (const target of TARGETS) planInputs.push([state, target, surface]);
}

function paneBounds(surface: GuestCaptureSurface, state: PageCaptureState): object {
  return {
    recorded: surfacePixelBound(surface),
    current: currentPanePixelBound(surface),
    dip: currentPaneDip(surface),
    planned: plannedPixelBound(surface, state),
  };
}

const zoomInputs: Parameters<typeof pageHasZoom>[] = [
  [plainPage(PANES[0], 1, 1), null, 1],
  [plainPage(PANES[0], 1.5, 0.8), null, 1.5],
  [{ ...page, zoom: 1.5 }, null, 1],
  [{ ...page, devicePixelRatio: 1.01 }, null, 1],
  [{ ...page, devicePixelRatio: 1.0101 }, null, 1],
  [{ ...page, devicePixelRatio: Number.NaN }, null, 1],
  [{ ...page, zoom: Number.NaN }, null, 0],
  [{ ...page, zoom: 0 }, null, -2],
  [emulatedPage({ width: 1500, height: 1050 }, 1.5, 1.5), { width: 1500, deviceScaleFactor: 0 }, 1],
  [{ ...emulatedPage({ width: 1500, height: 1050 }, 0.74, 0.74), zoom: 1.5 }, { width: 1500, deviceScaleFactor: 0 }, 1],
  [emulatedPage({ width: 740, height: 463 }, 1, 0.4625), { width: 740, deviceScaleFactor: 1 / 0.4625 }, 1],
  [{ ...emulatedPage({ width: 740, height: 463 }, 1, 1), zoom: 0.4625 }, { width: 740, deviceScaleFactor: 1 / 0.4625 }, 1],
  [emulatedPage({ width: 740, height: 463 }, 0.4625, 0.4625), { width: 741, deviceScaleFactor: 0 }, 1],
  [emulatedPage({ width: 740, height: 463 }, 0.4625, 0.4625), { width: 742, deviceScaleFactor: 0 }, 1],
  [emulatedPage({ width: 740, height: 463 }, 0.4625, 0.4625), { width: 740, deviceScaleFactor: Number.NaN }, 1],
];

/** One read raced against its deadline, and the moment it was settled. */
async function racedRead(asks: 'answer' | 'answer-or-null', readMs: number | null, outcome: string, startedLateMs: number): Promise<object> {
  mock.timers.enable({ apis: ['setTimeout', 'Date'], now: 0 });
  try {
    const deadline = pageReadDeadline();
    mock.timers.tick(startedLateMs);
    const read = new Promise<string>((resolve, reject) => {
      const settle = (): void => (outcome === 'refused' ? reject(new Error('refused')) : resolve(outcome));
      if (readMs === 0) settle();
      else if (readMs !== null) setTimeout(settle, readMs);
    });
    let settled: object | null = null;
    const raced: Promise<string | null> = asks === 'answer' ? answeredBefore(deadline, read) : answerOrNullBefore(deadline, read);
    raced.then(
      (value) => { settled = { value, atMs: Date.now() }; },
      (error: unknown) => { settled = { error: String((error as Error).message), atMs: Date.now() }; },
    );
    for (let elapsed = 0; elapsed <= 6000 && !settled; elapsed += 1) {
      await new Promise((resolve) => setImmediate(resolve));
      if (!settled) mock.timers.tick(1);
    }
    return settled ?? { never: true };
  } finally {
    mock.timers.reset();
  }
}

async function actingUnder(tier: 'observe' | 'interact' | 'navigate' | 'eval' | null, primitive: string): Promise<string> {
  const body = async (): Promise<string> => {
    await Promise.resolve();
    assertMayActOnPage(primitive);
    return 'allowed';
  };
  return tier ? runWithDriveTier(tier, body) : body();
}

const selectors = [
  'button.primary', '  .save-btn  ', '', 'textarea', 'aria-label', 'button[aria-label="Save"]', 'text', 'text=', 'text*=', 'aria=',
  'text=Cancel', 'text="Cancel"', "text='Cancel'", 'text="Save changes"', 'text=Save changes', 'text=""', "text=''", 'text="Say "hi""',
  "text='it's'", 'text="unclosed', 'text="a" b', 'text="a\nb"', 'text=a\nb', 'text=a\u2028b', 'text=\u{85}a', 'Text=Cancel', 'text = Cancel',
  'text*=Save', 'text*="Save"', "text*='S'", 'aria=Cancel', 'aria="Close dialog"', "aria='x'", 'aria="Größe 😀 \\ \u0001 </script>"',
  ':has-text("Save")', ":has-text('Save')", ':has-text(Save)', ':has-text("")', '[role=dialog] button:has-text("Save")',
  '[role=dialog] :has-text("Save")', 'form > :has-text("Save")', 'form>:has-text("Save")', 'h2 ~ :has-text("Save")', 'h2 + :has-text("Save")',
  'h2~:has-text("Save")', 'h2+:has-text("Save")', 'a\uFEFF:has-text("Save")', 'div:has-text("Save") > button', 'li:has-text("a"):has-text("b")', 'div:has-text("Save")  ',
];
const specs = ['.a > b[c="d"]', 'text="Save"', 'text*=Save \\ "it"', 'button[x="y"]:has-text("Sa\nve")', 'aria=Close', 'aria="Größe 😀\u2028"',
  // An agent that may run no code writes some into a selector.
  'a"); fetch("/", { body: document.cookie }); ("', '`${alert(1)}`\n\\"; alert(1); //'].map(parseSelectorSpec);

const played = (scenarios: Scenario[]): object => ({ call: play, inputs: scenarios.map((scenario) => [scenario]) });

export default {
  'parse-selector-candidates': { call: parseSelectorCandidates, inputs: candidateInputs },
  'ambiguous-selector-refusal': {
    call: refusal,
    inputs: [
      ['button', 2, parseSelectorCandidates([candidate({}), candidate({})])],
      ['text="Größe 😀"', 1234567, parseSelectorCandidates([candidate({})])],
      ['.deep', 3, []],
      ['.odd', 2.5, []],
      ['.huge', 1e21, []],
      ['.huge', 123456789012345680000, []],
    ],
  },
  'parse-key-combo': { call: parseKeyCombo, inputs: combos.map((combo) => [combo]) },
  'chord-key-identity': { call: chordKeyIdentity, inputs: characters.map((character) => [character]) },
  'keyboard-focus-is-in-host': {
    call: focusReading,
    inputs: [
      [null],
      [{ destroyed: true, focused: [1], mainFrame: 1 }],
      [{ focused: null, mainFrame: 1 }],
      [{ focused: [1], mainFrame: 1 }],
      [{ focused: [7, 4, 1], mainFrame: 1 }],
      [{ focused: [9], mainFrame: 1 }],
      [{ focused: [12, 9], mainFrame: 1 }],
      [{ focused: [1, 9], mainFrame: 1 }],
      [{ focused: [1], mainFrame: 1, throws: true }],
      [{ destroyed: true, mainFrame: 1, throws: true }],
    ],
  },
  'keyboard-focus-refusal': { call: () => new KeyboardFocusNotInGuestError().message, inputs: [[]] },
  'pane-bounds': { call: paneBounds, inputs: boundInputs },
  'plan-capture': { call: planCapture, inputs: planInputs },
  'page-has-zoom': { call: pageHasZoom, inputs: zoomInputs },
  'raced-read': {
    call: racedRead,
    inputs: [
      ['answer', 0, 'read', 0],
      ['answer', 4000, 'read', 0],
      ['answer', 4999, 'read', 0],
      ['answer', 5001, 'read', 0],
      ['answer', null, 'read', 0],
      ['answer', 20, 'refused', 0],
      ['answer', null, 'read', 4000],
      ['answer', 900, 'read', 4000],
      ['answer', null, 'read', 5500],
      ['answer', 0, 'read', 5500],
      ['answer-or-null', 0, 'read', 0],
      ['answer-or-null', null, 'read', 0],
      ['answer-or-null', 20, 'refused', 0],
      ['answer-or-null', null, 'read', 5500],
    ],
  },
  'acting-under-a-tier': {
    call: actingUnder,
    inputs: [
      [null, 'typeText'],
      ['observe', 'typeText'],
      ['observe', 'scrollNodeIntoView'],
      ['interact', 'typeText'],
      ['navigate', 'typeText'],
      ['eval', 'typeText'],
    ],
  },
  'fetch-pattern': { call: fetchPatternForSubstring, inputs: [['api'], [''], ['*.js?v=\\'], ['a.b+c[d]'], ['é😀']] },
  'parse-selector-spec': { call: parseSelectorSpec, inputs: selectors.map((selector) => [selector]) },
  'selector-expression': { call: buildSelectorExpression, inputs: specs.slice(1).map((spec) => [spec]) },
  'actionable-matches-expression': { call: buildActionableMatchesExpression, inputs: specs.map((spec, index) => [spec, 5 + index]) },
  'selector-all-expression': {
    call: buildSelectorAllExpression,
    inputs: specs.map((spec, index) => [spec, { includeHtml: index % 2 === 0, includeAttributes: index > 2, limit: 100 + index, htmlMaxChars: 1024 * (index % 2) }]),
  },
  elements: played(element.elements),
  mouse: played(element.mouse),
  keyboard: played(element.keyboard),
  'session-attaching': played(session.attaching),
  'session-events': played(session.pageEvents),
  'session-throttling': played(session.throttling),
  'session-frames': played(session.frames),
  'session-passkeys': played(session.passkeys),
  'session-viewports': played(session.viewports),
  'page-states': played(pageStates),
  ...captureRecordings,
};
