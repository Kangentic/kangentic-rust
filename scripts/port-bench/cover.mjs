/**
 * A plain window that lies over the one of the app, for a script that asks what the app does where nobody sees it. It takes no
 * keyboard and has no place on the taskbar. Windows only.
 */
import { createRequire } from 'node:module';
import { placeOf } from './system.mjs';

const OVERLAPPED = 0x00cf0000;
/** Windows gives such a window no keyboard, whatever happens to it. */
const NEVER_ACTIVE = 0x08000000;
const SHOW_WITHOUT_FOCUS = 4;
const TOPMOST = -1;
const NOT_TOPMOST = -2;
/** SWP_NOSIZE, SWP_NOMOVE and SWP_NOACTIVATE. */
const ONLY_IN_DEPTH = 0x0001 | 0x0002 | 0x0010;
/** SWP_NOZORDER and SWP_NOACTIVATE. */
const KEEP_ITS_DEPTH = 0x0004 | 0x0010;
/** A window whose program takes no messages counts as hung, and Windows draws another one in its place. */
const PUMP_MS = 15;
const HIDE = 0;
const BOTTOM = 1;
/** SWP_SHOWWINDOW. */
const SHOW_WHERE_IT_IS = 0x0040;

let windowsApi = null;
function api() {
  if (windowsApi) return windowsApi;
  const user32 = createRequire(import.meta.url)('koffi').load('user32.dll');
  windowsApi = {
    create: user32.func('intptr_t CreateWindowExW(uint32_t, str16, str16, uint32_t, int, int, int, int, intptr_t, intptr_t, intptr_t, void *)'),
    destroy: user32.func('int DestroyWindow(intptr_t)'),
    show: user32.func('int ShowWindow(intptr_t, int)'),
    place: user32.func('int SetWindowPos(intptr_t, intptr_t, int, int, int, int, uint32_t)'),
    peek: user32.func('int PeekMessageW(void *, intptr_t, uint32_t, uint32_t, uint32_t)'),
    dispatch: user32.func('intptr_t DispatchMessageW(void *)'),
  };
  return windowsApi;
}

/** Puts a window in front of all others, without the keyboard. It does not stay there when another one comes. */
export function bringUp({ handle }) {
  for (const depth of [TOPMOST, NOT_TOPMOST]) api().place(handle, depth, 0, 0, 0, 0, ONLY_IN_DEPTH);
}

/** Puts a cover in front of all others and its window right behind it, so that at no moment anything of the window is seen. */
export function bringUpUnder(cover, { handle }) {
  bringUp(cover);
  api().place(handle, cover.handle, 0, 0, 0, 0, ONLY_IN_DEPTH);
}

/** Puts a cover behind all other windows and its window behind that one, so that nobody at the computer has either in the way. */
export function sendUnder(cover, { handle }) {
  api().place(cover.handle, BOTTOM, 0, 0, 0, 0, ONLY_IN_DEPTH);
  api().place(handle, cover.handle, 0, 0, 0, 0, ONLY_IN_DEPTH);
}

/**
 * Opens a cover over a window, this many pixels larger at each side. `leavesFree` pixels of the window stay to be seen at its left. With
 * `isBehind` both lie behind all other windows, from the first moment.
 */
export function openCover(window, { around = 12, leavesFree = 0, isBehind = false } = {}) {
  const { create, destroy, show, place, peek, dispatch } = api();
  const placeFor = (free) => {
    const { x, y, width, height } = placeOf(window);
    const left = free > 0 ? x + free : x - around;
    return [left, y - around, x + width + around - left, height + 2 * around];
  };
  const handle = create(NEVER_ACTIVE, 'STATIC', 'The cover of a test', OVERLAPPED, ...placeFor(leavesFree), 0, 0, 0, null);
  if (Number(handle) === 0) throw new Error('Windows made no cover');
  if (isBehind) {
    sendUnder({ handle }, window);
    place(handle, 0, 0, 0, 0, 0, ONLY_IN_DEPTH | KEEP_ITS_DEPTH | SHOW_WHERE_IT_IS);
  } else {
    show(handle, SHOW_WITHOUT_FOCUS);
    bringUp({ handle });
  }
  let other = 0;
  let busy = null;
  const stir = () => {
    const [left, top, width, height] = placeFor(0);
    other ||= create(NEVER_ACTIVE, 'STATIC', 'The cover of a test, too', OVERLAPPED, left + 40, top + 40, 200, 100, 0, 0, 0, null);
    let turn = 0;
    busy = setInterval(() => {
      turn += 1;
      place(handle, 0, left - (turn % 2), top, width, height, KEEP_ITS_DEPTH);
      if (turn % 2 === 0) show(other, HIDE);
      else place(other, isBehind ? BOTTOM : 0, 0, 0, 0, 0, 0x0001 | 0x0002 | 0x0010 | SHOW_WHERE_IT_IS);
    }, PUMP_MS);
  };
  const message = Buffer.alloc(48);
  const pump = setInterval(() => { while (peek(message, 0, 0, 0, 1)) dispatch(message); }, PUMP_MS);
  return {
    handle,
    leaveFree: (free) => place(handle, 0, ...placeFor(free), KEEP_ITS_DEPTH),
    /** From now on the cover moves by a pixel, and another window comes or goes, some 60 times a second. All stays covered. */
    stir,
    close: () => {
      clearInterval(pump);
      clearInterval(busy);
      if (other) destroy(other);
      destroy(handle);
    },
  };
}
