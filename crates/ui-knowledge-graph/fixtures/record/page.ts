// The page the originals' hooks run on here: a canvas whose WebGL only counts, and the few hooks of React they use.
import { i18n } from '@lingui/core';
import * as React from 'react';

export class Heard {
  private listeners: Array<[string, (event: unknown) => void]> = [];
  addEventListener(name: string, listener: (event: unknown) => void): void { this.listeners.push([name, listener]); }
  removeEventListener(name: string, listener: (event: unknown) => void): void {
    const at = this.listeners.findIndex((entry) => entry[0] === name && entry[1] === listener);
    if (at !== -1) this.listeners.splice(at, 1);
  }
  tell(name: string, event: unknown): void {
    for (const [known, listener] of [...this.listeners]) if (known === name) listener(event);
  }
  get count(): number { return this.listeners.length; }
}

/** A graphics card that draws nothing and notes what it was asked to draw. */
function graphicsCard(drawn: string[], stretch: (width: number, height: number) => void): unknown {
  const POINTS = 0;
  const named = new Map<string, number>([['POINTS', POINTS], ['LINES', 1], ['VERSION', 7938], ['VIEWPORT', 2978], ['SCISSOR_BOX', 3088]]);
  const number = (name: string): number => {
    if (!named.has(name)) named.set(name, 100_000 + named.size);
    return named.get(name) as number;
  };
  const known: Record<string, unknown> = {
    getContextAttributes: () => ({ alpha: true }),
    getExtension: () => null,
    getSupportedExtensions: () => [],
    getParameter: (name: number) => {
      if (name === number('VERSION')) return 'WebGL 2.0';
      return name === number('VIEWPORT') || name === number('SCISSOR_BOX') ? [0, 0, 1, 1] : 16;
    },
    getShaderPrecisionFormat: () => ({ precision: 23, rangeMin: 127, rangeMax: 127 }),
    getProgramParameter: (_: unknown, name: number) => (name === number('LINK_STATUS') ? true : 0),
    getShaderParameter: () => true,
    getShaderInfoLog: () => '',
    getProgramInfoLog: () => '',
    getAttribLocation: () => -1,
    isContextLost: () => false,
    viewport: (_x: number, _y: number, width: number, height: number) => stretch(width, height),
    drawArrays: (shape: number) => { drawn.push(shape === POINTS ? 'points' : 'lines'); },
  };
  return new Proxy(known, {
    get: (target, name) => {
      const key = String(name);
      if (key in target) return target[key];
      if (/^[A-Z][A-Z0-9_]*$/.test(key)) return number(key);
      return key.startsWith('create') ? () => ({}) : () => undefined;
    },
  });
}

export class Canvas extends Heard {
  readonly ownerDocument = new Heard();
  readonly style: Record<string, string> = {};
  readonly drawn: string[] = [];
  width = 300;
  height = 150;
  /** What a picture is stretched over. */
  view = [300, 150];
  isConnected = true;
  private readonly card = graphicsCard(this.drawn, (width, height) => { this.view = [width, height]; });
  constructor(readonly around: { clientWidth: number; clientHeight: number }) { super(); }
  getContext(): unknown { return this.card; }
  getBoundingClientRect(): object { return { left: 0, top: 0, width: this.around.clientWidth, height: this.around.clientHeight }; }
  setAttribute(): void {}
  removeAttribute(): void {}
}

/** One component, drawn as React does it: every cleanup comes before the first effect. */
export class Drawn<Given, Result> {
  private hooks: unknown[] = [];
  private at = 0;
  private asked = false;
  private pending: Array<{ layout: boolean; end: () => void; start: () => void }> = [];
  result: Result | undefined;
  /** `arrived` puts what was drawn in the page, before the effects look for it. */
  constructor(private readonly draw: (given: Given) => Result, private given: Given, private readonly arrived: (result: Result) => void = () => {}) {}

  private slot<Value>(first: () => Value): { value: Value } {
    const at = this.at++;
    this.hooks[at] ??= { value: first() };
    return this.hooks[at] as { value: Value };
  }

  private effect(layout: boolean, create: () => void | (() => void), given?: unknown[]): void {
    const kept = this.slot<{ given?: unknown[]; end?: void | (() => void) } | null>(() => null);
    if (kept.value && given && kept.value.given?.every((value, index) => Object.is(value, given[index]))) return;
    const last = kept.value;
    const next: { given?: unknown[]; end?: void | (() => void) } = { given };
    this.pending.push({ layout, end: () => { kept.value = next; last?.end?.(); }, start: () => { next.end = create(); } });
  }

  render(given: Given = this.given): Result {
    this.given = given;
    do {
      const hooks = {
        useRef: (first: unknown) => this.slot(() => ({ current: first })).value,
        useState: (first: unknown) => {
          const kept = this.slot<unknown>(() => (typeof first === 'function' ? first() : first));
          return [kept.value, (change: unknown) => {
            const next = typeof change === 'function' ? change(kept.value) : change;
            this.asked ||= !Object.is(kept.value, next);
            kept.value = next;
          }];
        },
        useCallback: (call: unknown, given: unknown[]) => hooks.useMemo(() => call, given),
        useMemo: (make: () => unknown, given: unknown[]) => {
          const kept = this.slot<{ made: unknown; given: unknown[] } | null>(() => null);
          if (!kept.value?.given.every((value, index) => Object.is(value, given[index]))) kept.value = { made: make(), given };
          return kept.value?.made;
        },
        useContext: () => ({ i18n, _: i18n._.bind(i18n) }),
        useDebugValue: () => {},
        useSyncExternalStore: (_: unknown, read: () => unknown) => read(),
        useEffect: (create: () => void, given?: unknown[]) => this.effect(false, create, given),
        useLayoutEffect: (create: () => void, given?: unknown[]) => this.effect(true, create, given),
      };
      const internals = (React as unknown as Record<string, { H: unknown }>).__CLIENT_INTERNALS_DO_NOT_USE_OR_WARN_USERS_THEY_CANNOT_UPGRADE;
      const before = internals.H;
      internals.H = hooks;
      // A change while it draws throws this drawing away, its effects with it.
      try {
        do {
          this.asked = false;
          this.at = 0;
          this.pending = [];
          this.result = this.draw(given);
        } while (this.asked);
      } finally { internals.H = before; }
      this.arrived(this.result);
      const pending = this.pending.splice(0);
      for (const layout of [true, false]) {
        const turn = pending.filter((effect) => effect.layout === layout);
        for (const effect of turn) effect.end();
        for (const effect of turn) effect.start();
      }
    } while (this.asked);
    return this.result as Result;
  }

  /** All that its hooks hold, in their order. */
  values(): unknown[] {
    return this.hooks.map((hook) => (hook as { value: unknown }).value);
  }

  end(): void {
    for (const hook of this.hooks) (hook as { value?: { end?: () => void } }).value?.end?.();
    this.hooks = [];
  }
}
