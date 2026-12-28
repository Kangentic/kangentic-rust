/**
 * Runs a hook of the original with no component and no page around it.
 *
 * React asks one object for every hook call. This puts a small one in its place while a hook runs. It keeps
 * React's order: a render, then the layout effects, then the others, and every clean-up of a kind before its
 * effects. A changed state draws again in a microtask, and one that is the same value does not.
 */
import * as React from 'react';
import { endings } from './page';

type Cleanup = (() => void) | undefined;
type Effect = { run: () => void | (() => void); deps: unknown[] | undefined; cleanup: Cleanup };
type Slot = { value?: unknown; set?: unknown; deps?: unknown[]; effect?: Effect };

const internals = (React as unknown as Record<string, { H: unknown }>)
  .__CLIENT_INTERNALS_DO_NOT_USE_OR_WARN_USERS_THEY_CANNOT_UPGRADE;

const same = (left: unknown[] | undefined, right: unknown[] | undefined): boolean => left !== undefined && right !== undefined
  && left.length === right.length && left.every((value, index) => Object.is(value, right[index]));

export interface Mounted<Props, Result> {
  /** What the hook gave in its last render. */
  result: () => Result;
  /** Draws again with other values. */
  update: (props: Props) => void;
  unmount: () => void;
}

export function mount<Props, Result>(hook: (props: Props) => Result, initial: Props): Mounted<Props, Result> {
  const slots: Slot[] = [];
  let props = initial;
  let result: Result;
  let place = 0;
  let isLive = true;
  let isRendering = false;
  let rendersAgain = false;
  let isWaiting = false;

  const schedule = (): void => {
    if (isRendering) {
      rendersAgain = true;
      return;
    }
    if (isWaiting || !isLive) return;
    isWaiting = true;
    queueMicrotask(() => {
      if (isWaiting && isLive) render();
    });
  };
  const slot = (make: () => Slot): Slot => {
    if (place === slots.length) slots.push(make());
    place += 1;
    return slots[place - 1];
  };
  const change = (state: Slot, next: unknown): void => {
    if (Object.is(state.value, next)) return;
    state.value = next;
    schedule();
  };
  let layout: Array<[Slot, Effect]> = [];
  let passive: Array<[Slot, Effect]> = [];
  const effect = (queue: () => Array<[Slot, Effect]>) => (run: Effect['run'], deps?: unknown[]): void => {
    const known = slot(() => ({}));
    if (same(known.effect?.deps, deps)) return;
    queue().push([known, { run, deps, cleanup: undefined }]);
  };
  const usePassive = effect(() => passive);
  const memo = (make: () => unknown, deps?: unknown[]): unknown => {
    const known = slot(() => ({ value: make(), deps }));
    if (known.deps !== deps && !same(known.deps, deps)) Object.assign(known, { value: make(), deps });
    return known.value;
  };
  const dispatcher = {
    useState: (start: unknown) => {
      const state = slot(() => {
        const made: Slot = { value: typeof start === 'function' ? (start as () => unknown)() : start };
        made.set = (next: unknown) => { change(made, typeof next === 'function' ? (next as (value: unknown) => unknown)(made.value) : next); };
        return made;
      });
      return [state.value, state.set];
    },
    useReducer: (reduce: (state: unknown, action: unknown) => unknown, start: unknown, init?: (start: unknown) => unknown) => {
      const state = slot(() => {
        const made: Slot = { value: init ? init(start) : start };
        made.set = (action: unknown) => { change(made, reduce(made.value, action)); };
        return made;
      });
      return [state.value, state.set];
    },
    useRef: (start: unknown) => slot(() => ({ value: { current: start } })).value,
    useMemo: memo,
    useCallback: (callback: unknown, deps?: unknown[]) => memo(() => callback, deps),
    useEffect: usePassive,
    useLayoutEffect: effect(() => layout),
    useInsertionEffect: effect(() => layout),
    useSyncExternalStore: (subscribe: (listener: () => void) => () => void, read: () => unknown) => {
      const store = slot(() => ({}));
      store.value = read();
      const newest = slot(() => ({}));
      newest.value = read;
      const check = (): void => { if (!Object.is((newest.value as () => unknown)(), store.value)) schedule(); };
      usePassive(() => {
        check();
        return subscribe(check);
      }, [subscribe]);
      return store.value;
    },
    useDebugValue: () => undefined,
    useContext: (context: { _currentValue: unknown }) => context._currentValue,
    useId: () => slot(() => ({ value: `id-${slots.length}` })).value,
  };

  const run = (queue: Array<[Slot, Effect]>): void => {
    for (const [known] of queue) known.effect?.cleanup?.();
    for (const [known, next] of queue) {
      known.effect = next;
      next.cleanup = next.run() ?? undefined;
    }
  };
  const render = (): void => {
    isWaiting = false;
    layout = [];
    passive = [];
    const before = internals.H;
    internals.H = dispatcher;
    isRendering = true;
    try {
      do {
        rendersAgain = false;
        place = 0;
        layout.length = 0;
        passive.length = 0;
        result = hook(props);
      } while (rendersAgain);
    } finally {
      internals.H = before;
      isRendering = false;
    }
    const [first, second] = [layout, passive];
    run(first);
    run(second);
  };
  render();
  const unmount = (): void => {
    if (!isLive) return;
    isLive = false;
    for (const known of slots) known.effect?.cleanup?.();
  };
  endings.push(unmount);

  return {
    result: () => result,
    update: (next) => {
      props = next;
      render();
    },
    unmount,
  };
}
