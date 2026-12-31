import { describe, expect, it } from 'vitest';
import { inFrontNow, storyOf, wasLeft } from '../../scripts/port-bench/front-watch.mjs';

const windowOf = (title: string, isMinimized = false) => ({ handle: 1, pid: 40, program: 'one.exe', title, className: 'Form', isThere: true, isVisible: true, isMinimized });
const there = { isThere: true, isVisible: true, isMinimized: false };
const change = (now: typeof there | null, at = 0, isMinimized = false) => ({
  at, isFirst: false, window: windowOf('the app', true), before: now && { ...windowOf('an editor', isMinimized), now },
});

describe('who had the front of the screen', () => {
  it('tells a window that was left alone from one that somebody took the front from', () => {
    expect(wasLeft(change(there))).toBe(false);
    // It had the front minimized all the time, so it did not leave.
    expect(wasLeft(change({ ...there, isMinimized: true }, 0, true))).toBe(false);
    expect(wasLeft(change(null))).toBe(true);
    for (const gone of [{ isThere: false }, { isVisible: false }, { isMinimized: true }]) expect(wasLeft(change({ ...there, ...gone })), JSON.stringify(gone)).toBe(true);
  });

  it('is said once for each window, and once more when a window without an owner gets one', () => {
    const nameless = { ...windowOf(''), pid: 0 };
    const app = windowOf('the app');
    const never = () => { throw new Error('it is known already'); };
    expect(inFrontNow(undefined, 0, never)).toBeNull();
    expect(inFrontNow(null, 0, never)).toBeNull();
    expect(inFrontNow(null, 1, () => nameless)).toBe(nameless);
    expect(inFrontNow(nameless, 1, () => ({ ...nameless }))).toBe(nameless);
    expect(inFrontNow(nameless, 1, () => app)).toBe(app);
    expect(inFrontNow(app, 1, never)).toBe(app);
    expect(inFrontNow(app, 0, never)).toBeNull();
  });

  it('is told in order, with both windows and the steps of the script', () => {
    const first = { at: 1000, isFirst: true, window: windowOf('an editor'), before: null };
    const story = storyOf([first, change(there, 1500), change({ ...there, isThere: false }, 1900)], [{ at: 1200, step: 'the program starts' }]);
    expect(story.split('\n')).toEqual([
      '       0 ms  in front: "an editor" (class Form) of one.exe, process 40',
      '     200 ms  -- the program starts',
      '     500 ms  in front now: "the app" (class Form, minimized) of one.exe, process 40. Before: "an editor" (class Form) of one.exe, process 40, which is still there',
      '     900 ms  in front now: "the app" (class Form, minimized) of one.exe, process 40. Before: "an editor" (class Form) of one.exe, process 40, which is gone',
    ]);
  });
});
