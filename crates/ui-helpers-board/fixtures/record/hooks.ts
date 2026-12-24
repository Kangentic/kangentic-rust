import * as React from 'react';

type Internals = { H: unknown };
const internals = (React as unknown as Record<string, Internals>).__CLIENT_INTERNALS_DO_NOT_USE_OR_WARN_USERS_THEY_CANNOT_UPGRADE;

/**
 * Calls a hook the way React does on a component's first render, runs its effects at once, and gives back
 * what it returned and what a component does when it goes. `onStoreChange` is called where React would draw
 * the component again.
 */
export function mountHook<Result>(hook: () => Result, onStoreChange = () => {}): { result: Result; states: unknown[]; unmount: () => void } {
  const cleanups: (() => void)[] = [];
  const states: unknown[] = [];
  const before = internals.H;
  internals.H = {
    useState: (initial: unknown) => {
      const slot = states.push(typeof initial === 'function' ? (initial as () => unknown)() : initial) - 1;
      const set = (next: unknown) => { states[slot] = typeof next === 'function' ? (next as (previous: unknown) => unknown)(states[slot]) : next; };
      return [states[slot], set];
    },
    useSyncExternalStore: (subscribe: (listener: () => void) => () => void, read: () => unknown) => { cleanups.push(subscribe(onStoreChange)); return read(); },
    useMemo: (create: () => unknown) => create(),
    useCallback: (callback: unknown) => callback,
    useDebugValue: () => {},
    useEffect: (effect: () => (() => void) | undefined) => { const cleanup = effect(); if (cleanup) cleanups.push(cleanup); },
  };
  try {
    return { result: hook(), states, unmount: () => cleanups.forEach((cleanup) => cleanup()) };
  } finally {
    internals.H = before;
  }
}
