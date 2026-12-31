/**
 * The mouse and the keyboard of a computer with Windows, as a person has them, and what its windows say. A program cannot tell
 * this input from a real one. So it moves the mouse of whoever sits there, and runs on a computer of GitHub alone.
 */
import { createRequire } from 'node:module';
import { sleep } from '../../port-bench/cdp.mjs';

if (process.platform !== 'win32' || process.env.GITHUB_ACTIONS !== 'true') {
  throw new Error('This takes the mouse and the keyboard of the computer, so it runs only on a Windows computer of GitHub');
}

const koffi = createRequire(import.meta.url)('koffi');
const user32 = koffi.load('user32.dll');
const call = {
  sendInput: user32.func('uint32_t SendInput(uint32_t, void *, int)'),
  metric: user32.func('int GetSystemMetrics(int)'),
  awareOfScaling: user32.func('intptr_t SetThreadDpiAwarenessContext(intptr_t)'),
  windowBox: user32.func('int GetWindowRect(intptr_t, void *)'),
  innerBox: user32.func('int GetClientRect(intptr_t, void *)'),
  isLarge: user32.func('int IsZoomed(intptr_t)'),
  isMinimized: user32.func('int IsIconic(intptr_t)'),
  isVisible: user32.func('int IsWindowVisible(intptr_t)'),
  dpi: user32.func('uint32_t GetDpiForWindow(intptr_t)'),
  place: user32.func('int SetWindowPos(intptr_t, intptr_t, int, int, int, int, uint32_t)'),
  show: user32.func('int ShowWindow(intptr_t, int)'),
  bringToFront: user32.func('int SetForegroundWindow(intptr_t)'),
  findClass: user32.func('intptr_t FindWindowW(str16, intptr_t)'),
  aboutThread: user32.func('int GetGUIThreadInfo(uint32_t, void *)'),
  post: user32.func('int PostMessageW(intptr_t, uint32_t, uintptr_t, intptr_t)'),
  tellAll: user32.func('SendMessageTimeoutW', 'intptr_t', ['intptr_t', 'uint32_t', 'uintptr_t', 'str16', 'uint32_t', 'uint32_t', koffi.out(koffi.pointer('uintptr_t'))]),
  loadLayout: user32.func('intptr_t LoadKeyboardLayoutW(str16, uint32_t)'),
  scanCode: user32.func('uint32_t MapVirtualKeyExW(uint32_t, uint32_t, intptr_t)'),
  changeScreen: user32.func('int ChangeDisplaySettingsW(void *, uint32_t)'),
  parameters: user32.func('int SystemParametersInfoW(uint32_t, uint32_t, intptr_t, uint32_t)'),
  readParameter: user32.func('int SystemParametersInfoW(uint32_t, uint32_t, _Out_ uint32_t *, uint32_t)'),
};

/** All places are pixels of the screen, whatever the scaling is. */
call.awareOfScaling(-4);

const INPUT_BYTES = 40;
const MOVE = 0x8001;
const BUTTONS = {
  left: { down: 0x0002, up: 0x0004 }, right: { down: 0x0008, up: 0x0010 }, back: { down: 0x0080, up: 0x0100, data: 1 }, forward: { down: 0x0080, up: 0x0100, data: 2 },
};
const WHEEL = 0x0800;
/** One step of the wheel, as Windows counts it. */
const NOTCH = 120;
const KEY_UP = 0x0002;
const EXTENDED = 0x0001;
/** What Windows numbers the keys by. The last two are the ones of a German keyboard. */
export const KEY = {
  Backspace: 0x08, Enter: 0x0d, Shift: 0x10, Control: 0x11, Escape: 0x1b, Space: 0x20, Down: 0x28, F10: 0x79, AltRight: 0xa5, UDiaeresis: 0xba, DeadAcute: 0xdd,
};
const EXTENDED_KEYS = new Set([KEY.Down, KEY.AltRight]);
let layout = 0;

function send(bytes) {
  if (call.sendInput(1, bytes, INPUT_BYTES) !== 1) throw new Error('Windows took no input');
}

function mouse(flags, { x = 0, y = 0, data = 0 } = {}) {
  const bytes = Buffer.alloc(INPUT_BYTES);
  bytes.writeInt32LE(x, 8);
  bytes.writeInt32LE(y, 12);
  bytes.writeUInt32LE(data, 16);
  bytes.writeUInt32LE(flags, 20);
  send(bytes);
}

function key(code, isUp) {
  const bytes = Buffer.alloc(INPUT_BYTES);
  bytes.writeUInt32LE(1, 0);
  bytes.writeUInt16LE(code, 8);
  bytes.writeUInt16LE(call.scanCode(code, 0, layout), 10);
  bytes.writeUInt32LE((isUp ? KEY_UP : 0) | (EXTENDED_KEYS.has(code) ? EXTENDED : 0), 12);
  send(bytes);
}

export const screenSize = () => ({ width: call.metric(0), height: call.metric(1) });

export function moveTo({ x, y }) {
  const { width, height } = screenSize();
  // Windows counts the screen in 65536 parts, and a pixel begins at the part that is rounded up.
  mouse(MOVE, { x: Math.ceil((x * 65_536) / width), y: Math.ceil((y * 65_536) / height) });
}

export const press = (button = 'left') => mouse(BUTTONS[button].down, { data: BUTTONS[button].data });
export const release = (button = 'left') => mouse(BUTTONS[button].up, { data: BUTTONS[button].data });

/** Steps of the wheel, up or with a number below 0 down. */
export const turnWheel = (steps) => mouse(WHEEL, { data: (steps * NOTCH) >>> 0 });

export async function click(place, button = 'left', times = 1) {
  moveTo(place);
  await sleep(60);
  for (let time = 0; time < times; time += 1) {
    press(button);
    await sleep(30);
    release(button);
    await sleep(60);
  }
}

/** Pulls with the left button. With a `rest` it waits over the end, where a program that is dragged to answers in its own time. */
export async function pull(from, to, rest = 0) {
  moveTo(from);
  await sleep(100);
  press();
  await sleep(60);
  for (let step = 1; step <= 12; step += 1) {
    moveTo({ x: Math.round(from.x + ((to.x - from.x) * step) / 12), y: Math.round(from.y + ((to.y - from.y) * step) / 12) });
    await sleep(30);
  }
  for (let left = rest, side = 1; left > 0; left -= 100, side = -side) {
    moveTo({ x: to.x + side, y: to.y });
    await sleep(100);
  }
  release();
}

/** Presses the last key while the others are held. */
export async function type(...codes) {
  for (const code of codes) {
    key(code, false);
    await sleep(20);
  }
  for (const code of codes.toReversed()) {
    key(code, true);
    await sleep(20);
  }
}

/** Keeps a key down for as long as the work takes. */
export async function whileHeld(code, work) {
  key(code, false);
  await sleep(60);
  try {
    return await work();
  } finally {
    key(code, true);
    await sleep(60);
  }
}

export const letter = (character) => character.toUpperCase().charCodeAt(0);

const boxOf = (read, handle) => {
  const box = Buffer.alloc(16);
  if (!read(handle, box)) throw new Error(`Windows does not say where the window ${handle} is`);
  const [left, top, right, bottom] = [0, 4, 8, 12].map((offset) => box.readInt32LE(offset));
  return { x: left, y: top, width: right - left, height: bottom - top };
};
export const placeOf = (handle) => boxOf(call.windowBox, handle);
export const insideSizeOf = (handle) => boxOf(call.innerBox, handle);
export const isLarge = (handle) => call.isLarge(handle) !== 0;
export const isMinimized = (handle) => call.isMinimized(handle) !== 0;
export const scaleOf = (handle) => call.dpi(handle) / 96;
export const bringToFront = (handle) => call.bringToFront(handle) !== 0;

/** Takes a window off the screen, or puts it back without giving it the keyboard. */
export const hide = (handle) => { call.show(handle, 0); };
export const showAgain = (handle) => { call.show(handle, 4); };

/** Over all other windows, without giving it the keyboard. */
export function lift(handle) {
  const inDepthOnly = 0x0001 | 0x0002 | 0x0010;
  for (const place of [-1, -2]) call.place(handle, place, 0, 0, 0, 0, inDepthOnly);
}

/** Whether a menu of Windows is open. */
export function hasMenu() {
  const menu = call.findClass('#32768', 0);
  return Number(menu) !== 0 && call.isVisible(menu) !== 0;
}

/** Gives the window that has the keyboard another one, as a person does while the program runs. */
export function chooseKeyboard(name) {
  layout = call.loadLayout(name, 1);
  const about = Buffer.alloc(72);
  about.writeUInt32LE(72, 0);
  if (!call.aboutThread(0, about)) throw new Error('Windows does not say who has the keyboard');
  call.post(about.readBigInt64LE(16), 0x0050, 0, layout);
}

/** Says whether the screen took the size. */
export function resizeScreen(width, height) {
  const mode = Buffer.alloc(220);
  mode.writeUInt16LE(220, 68);
  mode.writeUInt32LE(0x0008_0000 | 0x0010_0000, 72);
  mode.writeUInt32LE(width, 172);
  mode.writeUInt32LE(height, 176);
  return call.changeScreen(mode, 0) === 0;
}

/** The scaling of the screen, in steps from the one Windows recommends. The settings of Windows change it with this too. */
export const scaleScreen = (steps) => call.parameters(0x009f, steps, 0, 1) !== 0;

/** For how many milliseconds after an input Windows keeps the front from a program that has not got it. */
export function lockTime() {
  const time = [0];
  if (!call.readParameter(0x2000, 0, time, 0)) throw new Error('Windows does not say how long it keeps the front');
  return time[0];
}

/** Tells every window that the colors of the system have changed. */
export const tellOfColors = () => call.tellAll(0xffff, 0x001a, 0, 'ImmersiveColorSet', 0x0002, 1_000, [0]);
