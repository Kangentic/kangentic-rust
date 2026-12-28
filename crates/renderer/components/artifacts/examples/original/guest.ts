/**
 * The page inside a `<webview>`, for the walks: Electron has that element and no browser does. It is `stubViewer` of
 * `tests/ui/artifacts-view.spec.ts` for both pages, so it has to be JavaScript, because the original calls its methods.
 * `walks.ts` loads it. A walk speaks for the page with `guestSays` in its state, and says what it answers with
 * `guestAnswers`. The two stages hand both on through `window.guest`, and add `heard()` to what they heard.
 */

/** What happens in a page: an event of the element, or one of the viewer's own, which `next()` hands out. */
export type GuestSays = { event: string; on?: string; with?: Record<string, unknown> } | { viewer: Record<string, unknown> };

/** By the name of a viewer's method or of the element's. `{ error }` fails. */
export type GuestAnswers = Record<string, unknown>;

export interface GuestStage {
  startOver(): void;
  says(list: string): void;
  answers(answers: string): void;
  heard(): string;
}

interface Mark { number: number; pending?: boolean }

const VIEWER = 'artifact-viewer-webview';
/** What the viewer answers, as far as it matters. */
const USUAL: GuestAnswers = {
  show: { ok: true },
  reset: { x: 0, y: 0, zoom: 1 },
  fitView: { x: 0, y: 0, zoom: 0.8, fit: 'view' },
  fitWidth: { x: 0, y: 0, zoom: 0.9, fit: 'width' },
  showMarks: true,
  returnFromMarks: { x: 0, y: 0, zoom: 1 },
  capturePage: 'data:image/png;base64,UElDVFVSRQ==',
  getWebContentsId: 11,
  presence: 'present',
};

let answers: GuestAnswers = {};
let heard: unknown[] = [];
let marks: Mark[] = [];
let queued: unknown[] = [];
let waiter: ((events: unknown[]) => void) | null = null;

/** The port writes the keys of an object in the order of the alphabet, which no page sees. */
const sorted = (value: unknown): unknown => {
  if (Array.isArray(value)) return value.map(sorted);
  if (typeof value !== 'object' || value === null) return value;
  return Object.fromEntries(Object.entries(value).sort(([left], [right]) => (left < right ? -1 : 1)).map(([key, member]) => [key, sorted(member)]));
};

const answerOf = (name: string): unknown => {
  const answer = name in answers ? answers[name] : USUAL[name];
  if (typeof answer === 'object' && answer !== null && 'error' in answer) throw new Error(String(answer.error));
  return structuredClone(answer);
};

const nextEvents = () => new Promise((resolve) => {
  if (queued.length > 0) resolve(queued.splice(0));
  else waiter = resolve;
});

const run = async (element: HTMLElement, script: string): Promise<unknown> => {
  const called = /^window\.__kngViewer\.(\w+)\((.*)\)$/s.exec(script);
  if (!called) {
    // The other scripts are those of `captureGuestFrame`, which is another crate's.
    if (!script.startsWith('new Promise(')) return undefined;
    heard.push(['presence']);
    return answerOf('presence');
  }
  const [, name, given] = called;
  if (name === 'next') return nextEvents();
  const parsed = JSON.parse(`[${given}]`) as unknown[];
  heard.push([name, ...parsed.map(sorted)]);
  if (name === 'setMarks') marks = parsed[0] as Mark[];
  if (name === 'markPlaces' && !('markPlaces' in answers)) {
    return {
      width: element.clientWidth,
      height: element.clientHeight,
      marks: marks.map((mark) => ({ number: mark.number, pending: mark.pending === true, x: 200, y: 100 + mark.number * 60, width: 80, height: 30 })),
    };
  }
  return answerOf(name);
};

const on = (testId: string) => document.querySelector<HTMLElement>(`webview[data-testid="${testId}"]`);

const guest: GuestStage = {
  startOver: () => {
    answers = {};
    heard = [];
    marks = [];
    queued = [];
    waiter = null;
  },
  answers: (more) => { answers = { ...answers, ...(JSON.parse(more) as GuestAnswers) }; },
  says: (list) => {
    for (const said of JSON.parse(list) as GuestSays[]) {
      if ('event' in said) {
        const element = on(said.on ?? VIEWER);
        if (!element) throw new Error(`there is no ${said.on ?? VIEWER}`);
        element.dispatchEvent(Object.assign(new Event(said.event), said.with));
      } else if (waiter) {
        const tell = waiter;
        waiter = null;
        tell([said.viewer]);
      } else queued.push(said.viewer);
    }
  },
  heard: () => JSON.stringify(heard.splice(0)),
};

/** On every element, because a `<webview>` has no class of its own here. */
const install = () => {
  const page = HTMLElement.prototype;
  const { focus } = page;
  const calls = (name: string) => function () {
    heard.push([name]);
    return answerOf(name);
  };
  Object.assign(page, {
    getWebContentsId: () => answerOf('getWebContentsId'),
    executeJavaScript(this: HTMLElement, script: string) { return run(this, script); },
    capturePage: async () => {
      heard.push(['capturePage']);
      const url = answerOf('capturePage');
      return { toDataURL: () => url, isEmpty: () => !url, getSize: () => ({ width: 1, height: 1 }) };
    },
    canGoBack: () => answerOf('canGoBack') === true,
    canGoForward: () => answerOf('canGoForward') === true,
    goBack: calls('goBack'),
    goForward: calls('goForward'),
    focus(this: HTMLElement, ...given: []) {
      if (this.localName === 'webview') heard.push(['focus', this.dataset.testid]);
      else focus.apply(this, given);
    },
  });
  Object.assign(window, { guest });
  // A pane nobody looks at makes the bytes of a picture a second late, when the next walk plays already.
  HTMLCanvasElement.prototype.toBlob = function (made, type, quality) {
    const [head, bytes] = this.toDataURL(type, quality).split(',');
    const blob = new Blob([Uint8Array.from(atob(bytes), (letter) => letter.charCodeAt(0))], { type: /:(.*?);/.exec(head)?.[1] });
    queueMicrotask(() => made(blob));
  };
};
// A recording draws the walks with no page.
if (typeof window !== 'undefined' && typeof HTMLElement !== 'undefined' && !('guest' in window)) install();

export const guestStage = (): GuestStage | undefined => (globalThis as { window?: { guest?: GuestStage } }).window?.guest;
