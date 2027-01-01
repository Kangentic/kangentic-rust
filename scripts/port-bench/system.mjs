/**
 * What Windows says about processes, the processor, the display and the window in front. One system
 * call lists every process with its times and memory, so a sample costs a few milliseconds and does
 * not disturb what is being measured. The comparison is made on Windows only. In the test
 * container, where the agents are, the lists of processes come from `system-linux.mjs`, and there is no window to move.
 */
import { createRequire } from 'node:module';
import os from 'node:os';
import path from 'node:path';
import { sleep } from './cdp.mjs';
import { kindOfProcess, partsByKind } from './numbers.mjs';
import * as linux from './system-linux.mjs';

const SYSTEM_PERFORMANCE_INFORMATION = 2;
const SYSTEM_PROCESS_INFORMATION = 5;
const STATUS_INFO_LENGTH_MISMATCH = 0xc0000004;
const DISPLAY_REFRESH = 116;
const [DISPLAY_WIDTH, DISPLAY_HEIGHT] = [8, 10];
const COPY_PIXELS = 0x00cc0020;
/** Takes one pixel of several, and mixes none. */
const LEAVE_PIXELS_OUT = 3;
const PAGE_BYTES = 4096;
const PROCESS_QUERY_LIMITED_INFORMATION = 0x1000;
const PROCESS_COMMAND_LINE_INFORMATION = 60;
const LONGEST_PATH = 32_768;
const TICKS_PER_MS = 10_000;
export const HWND_BOTTOM = 1;
/** SW_SHOWMINNOACTIVE and SW_SHOWNOACTIVATE: neither gives a window the keyboard. */
const MINIMIZE = 7;
const RESTORE = 4;
const AF_INET = 2;
const TCP_TABLE_OWNER_PID_LISTENER = 3;
const ERROR_INSUFFICIENT_BUFFER = 122;
/** MIB_TCPROW_OWNER_PID: state, own address, own port, other address, other port, process. */
const TCP_ROW_BYTES = 24;
/** SWP_NOSIZE, SWP_NOMOVE and SWP_NOACTIVATE. */
export const MOVE_ONLY_IN_DEPTH = 0x0001 | 0x0002 | 0x0010;
/** SWP_NOZORDER and SWP_NOACTIVATE. */
export const KEEP_ITS_DEPTH = 0x0004 | 0x0010;

const WM_CLOSE = 0x0010;
/** `RedrawWindow`: all of the window, and before the call comes back. */
const ALL_AT_ONCE = 0x0101;
/** `GetPixel` for a place that cannot be read. */
const NO_COLOR = 0xffffffff;
export const SHOW_WITHOUT_FOCUS = 4;
const WITH_ITS_WEB_PAGE = 2;
const isLinux = process.platform === 'linux';
let windowsApi = null;

function api() {
  if (windowsApi) return windowsApi;
  if (process.platform !== 'win32') throw new Error('port-bench reads processes through Windows and runs only there');
  const koffi = createRequire(import.meta.url)('koffi');
  const ntdll = koffi.load('ntdll.dll');
  const kernel32 = koffi.load('kernel32.dll');
  const user32 = koffi.load('user32.dll');
  const gdi32 = koffi.load('gdi32.dll');
  const iphlpapi = koffi.load('iphlpapi.dll');
  windowsApi = {
    addressOf: (buffer) => BigInt(koffi.address(buffer)),
    listProcesses: ntdll.func('uint32_t NtQuerySystemInformation(int, void *, uint32_t, _Out_ uint32_t *)'),
    askProcess: ntdll.func('uint32_t NtQueryInformationProcess(intptr_t, int, void *, uint32_t, _Out_ uint32_t *)'),
    systemTimes: kernel32.func('int GetSystemTimes(_Out_ int64_t *, _Out_ int64_t *, _Out_ int64_t *)'),
    openProcess: kernel32.func('intptr_t OpenProcess(uint32_t, int, uint32_t)'),
    closeHandle: kernel32.func('int CloseHandle(intptr_t)'),
    imageName: kernel32.func('int QueryFullProcessImageNameW(intptr_t, uint32_t, void *, _Inout_ uint32_t *)'),
    foregroundWindow: user32.func('intptr_t GetForegroundWindow()'),
    windowProcess: user32.func('uint32_t GetWindowThreadProcessId(intptr_t, _Out_ uint32_t *)'),
    nextWindow: user32.func('intptr_t FindWindowExW(intptr_t, intptr_t, intptr_t, intptr_t)'),
    nextOfClass: user32.func('intptr_t FindWindowExW(intptr_t, intptr_t, str16, intptr_t)'),
    sendMessage: user32.func('intptr_t SendMessageTimeoutW(intptr_t, uint32_t, uintptr_t, intptr_t, uint32_t, uint32_t, _Out_ uintptr_t *)'),
    isVisible: user32.func('int IsWindowVisible(intptr_t)'),
    isMinimized: user32.func('int IsIconic(intptr_t)'),
    isEnabled: user32.func('int IsWindowEnabled(intptr_t)'),
    isThere: user32.func('int IsWindow(intptr_t)'),
    className: user32.func('int GetClassNameW(intptr_t, _Out_ void *, int)'),
    titleLength: user32.func('int GetWindowTextLengthW(intptr_t)'),
    title: user32.func('int GetWindowTextW(intptr_t, _Out_ void *, int)'),
    setWindowPosition: user32.func('int SetWindowPos(intptr_t, intptr_t, int, int, int, int, uint32_t)'),
    showWindow: user32.func('int ShowWindow(intptr_t, int)'),
    windowBox: user32.func('int GetWindowRect(intptr_t, void *)'),
    toScreen: user32.func('int ClientToScreen(intptr_t, void *)'),
    paintWindow: user32.func('int PrintWindow(intptr_t, intptr_t, uint32_t)'),
    screenContext: user32.func('intptr_t GetDC(intptr_t)'),
    releaseContext: user32.func('int ReleaseDC(intptr_t, intptr_t)'),
    paintAgain: user32.func('int RedrawWindow(intptr_t, intptr_t, intptr_t, uint32_t)'),
    colorAt: gdi32.func('uint32_t GetPixel(intptr_t, int, int)'),
    deviceCapability: gdi32.func('int GetDeviceCaps(intptr_t, int)'),
    pictureContext: gdi32.func('intptr_t CreateCompatibleDC(intptr_t)'),
    deleteContext: gdi32.func('int DeleteDC(intptr_t)'),
    picture: gdi32.func('intptr_t CreateCompatibleBitmap(intptr_t, int, int)'),
    stretchMode: gdi32.func('int SetStretchBltMode(intptr_t, int)'),
    stretch: gdi32.func('int StretchBlt(intptr_t, int, int, int, int, intptr_t, int, int, int, int, uint32_t)'),
    select: gdi32.func('intptr_t SelectObject(intptr_t, intptr_t)'),
    deleteObject: gdi32.func('int DeleteObject(intptr_t)'),
    pixelsOf: gdi32.func('int GetDIBits(intptr_t, intptr_t, uint32_t, uint32_t, void *, void *, uint32_t)'),
    tcpTable: iphlpapi.func('uint32_t GetExtendedTcpTable(void *, _Inout_ uint32_t *, int, uint32_t, int, uint32_t)'),
  };
  return windowsApi;
}

let processBuffer = null;

/**
 * Every process, with its start time, processor time and memory. `privateBytes` is the private working set, the part
 * that is in memory now. `commitBytes` is all it asked for, which giving pages back to Windows does not lower.
 * `committedBytes` is what Windows has promised it, in memory or not, and `peakCommittedBytes` the most it ever had. `cpuMs` is what Windows
 * charges in ticks of 15.6 ms, as in the time of the whole computer. A nearly idle program can fall
 * between the ticks and read as 0, so `exactCpuMs` has the same time from the cycles it ran.
 */
export function readProcesses() {
  if (isLinux) return linux.readProcesses();
  const cyclesPerMs = os.cpus()[0].speed * 1000;
  const { listProcesses, addressOf } = api();
  processBuffer ??= Buffer.alloc(4 * 1024 * 1024);
  const needed = [0];
  let status = listProcesses(SYSTEM_PROCESS_INFORMATION, processBuffer, processBuffer.length, needed);
  while (status === STATUS_INFO_LENGTH_MISMATCH) {
    processBuffer = Buffer.alloc(needed[0] + 1024 * 1024);
    status = listProcesses(SYSTEM_PROCESS_INFORMATION, processBuffer, processBuffer.length, needed);
  }
  if (status !== 0) throw new Error(`Windows refused the process list (0x${status.toString(16)})`);
  const base = addressOf(processBuffer);
  const processes = [];
  let offset = 0;
  for (;;) {
    const nameBytes = processBuffer.readUInt16LE(offset + 56);
    const nameStart = nameBytes === 0 ? 0 : Number(processBuffer.readBigUInt64LE(offset + 64) - base);
    processes.push({
      name: processBuffer.toString('utf16le', nameStart, nameStart + nameBytes).toLowerCase(),
      privateBytes: Number(processBuffer.readBigInt64LE(offset + 8)),
      commitBytes: Number(processBuffer.readBigUInt64LE(offset + 200)),
      threads: processBuffer.readUInt32LE(offset + 4),
      startedAt: processBuffer.readBigInt64LE(offset + 32),
      cpuMs: Number(processBuffer.readBigInt64LE(offset + 40) + processBuffer.readBigInt64LE(offset + 48)) / TICKS_PER_MS,
      exactCpuMs: Number(processBuffer.readBigUInt64LE(offset + 24)) / cyclesPerMs,
      pid: Number(processBuffer.readBigUInt64LE(offset + 80)),
      parentPid: Number(processBuffer.readBigUInt64LE(offset + 88)),
      committedBytes: Number(processBuffer.readBigUInt64LE(offset + 184)),
      peakCommittedBytes: Number(processBuffer.readBigUInt64LE(offset + 192)),
    });
    const next = processBuffer.readUInt32LE(offset);
    if (next === 0) return processes;
    offset += next;
  }
}

/** The full path of a process's program, or null when Windows does not say. */
export function executableOf(pid) {
  if (isLinux) return linux.executableOf(pid);
  const { openProcess, closeHandle, imageName } = api();
  const handle = openProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
  if (Number(handle) === 0) return null;
  try {
    const name = Buffer.alloc(LONGEST_PATH * 2);
    const length = [LONGEST_PATH];
    return imageName(handle, 0, name, length) === 0 ? null : name.toString('utf16le', 0, length[0] * 2);
  } finally {
    closeHandle(handle);
  }
}

/** What a process was started with, or an empty text when Windows does not say. Its environment is never read. */
export function commandLineOf(pid) {
  if (isLinux) return linux.commandLineOf(pid);
  const { openProcess, closeHandle, askProcess } = api();
  const handle = openProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
  if (Number(handle) === 0) return '';
  try {
    // A UNICODE_STRING of 16 bytes, and the text right behind it.
    const answer = Buffer.alloc(16 + LONGEST_PATH * 2);
    const status = askProcess(handle, PROCESS_COMMAND_LINE_INFORMATION, answer, answer.length, [0]);
    return status === 0 ? answer.toString('utf16le', 16, 16 + answer.readUInt16LE(0)) : '';
  } finally {
    closeHandle(handle);
  }
}

/**
 * The program's processes, split into its own and those of the agents it runs.
 *
 * A parent id can belong to a process that ended and was reused, so a child has to be younger than
 * its parent. `agentHosts` names the programs a terminal starts: one of them, and everything below
 * it, counts as the agents' side. `coreExecutable` adds a program's processes that left the tree, such
 * as a core that outlives its window, when they started after the root. It compares the whole path,
 * because these processes are ended at the close, and the user's own app can have the same file name. `alsoRoot` is one more
 * process that belongs to it with all below it, such as the browser that stands for the port's web view.
 */
export function programProcesses(processes, root, { agentHosts, coreExecutable = null, alsoRoot = null, pathOf = executableOf }) {
  const rootProcess = processes.find((entry) => entry.pid === root.pid && entry.startedAt === root.startedAt);
  const corePath = coreExecutable?.toLowerCase();
  const cores = coreExecutable === null ? [] : processes.filter((entry) => (
    entry.startedAt > root.startedAt
    && entry.name === path.basename(corePath)
    && pathOf(entry.pid)?.toLowerCase() === corePath
  ));
  const also = alsoRoot === null ? [] : processes.filter((entry) => entry.pid === alsoRoot);
  const children = new Map();
  for (const entry of processes) {
    if (entry.pid === 0) continue;
    children.set(entry.parentPid, [...(children.get(entry.parentPid) ?? []), entry]);
  }
  const program = new Map();
  const agents = new Map();
  const visit = (entry, isAgent) => {
    if (program.has(entry.pid) || agents.has(entry.pid)) return;
    const onAgentSide = isAgent || agentHosts.includes(entry.name);
    (onAgentSide ? agents : program).set(entry.pid, entry);
    for (const child of children.get(entry.pid) ?? []) {
      if (child.startedAt >= entry.startedAt) visit(child, onAgentSide);
    }
  };
  for (const entry of [rootProcess, ...cores, ...also]) if (entry) visit(entry, false);
  return { program: [...program.values()], agents: [...agents.values()] };
}

/** Whether a program of this computer listens on the port, asked without connecting to it. */
export function isListening(port) {
  const { tcpTable } = api();
  let table = Buffer.alloc(64 * 1024);
  const length = [table.length];
  let status = tcpTable(table, length, 0, AF_INET, TCP_TABLE_OWNER_PID_LISTENER, 0);
  while (status === ERROR_INSUFFICIENT_BUFFER) {
    table = Buffer.alloc(length[0] + 4096);
    length[0] = table.length;
    status = tcpTable(table, length, 0, AF_INET, TCP_TABLE_OWNER_PID_LISTENER, 0);
  }
  if (status !== 0) throw new Error(`Windows refused the list of ports (${status})`);
  for (let row = 0; row < table.readUInt32LE(0); row += 1) {
    if (table.readUInt16BE(4 + row * TCP_ROW_BYTES + 8) === port) return true;
  }
  return false;
}

/** The start time that, with the id, names one process for good. */
export function identify(pid) {
  const entry = readProcesses().find((candidate) => candidate.pid === pid);
  return entry ? { pid, startedAt: entry.startedAt } : null;
}

const totalBytes = (processes) => processes.reduce((total, entry) => total + entry.privateBytes, 0);

/** Processor time the entries used since `before`. A process that is new since then counts whole. */
function cpuSince(before, after, field) {
  const earlier = new Map(before.map((entry) => [entry.pid, entry]));
  return after.reduce((total, entry) => {
    const previous = earlier.get(entry.pid);
    return total + entry[field] - (previous?.startedAt === entry.startedAt ? previous[field] : 0);
  }, 0);
}

function readBusyTime() {
  if (isLinux) return { busyMs: linux.containerUse().busyMs };
  const idle = [0];
  const kernel = [0];
  const user = [0];
  api().systemTimes(idle, kernel, user);
  // The kernel figure holds the idle time.
  return { busyMs: (Number(kernel[0]) + Number(user[0]) - Number(idle[0])) / TICKS_PER_MS };
}

/**
 * Start a measuring window. Calling the returned function ends it and says what the program, its
 * agents and everything else on the computer used. `getRoot` may answer null while nothing runs.
 */
export function startWindow(getRoot, options) {
  const startedAt = performance.now();
  const systemBefore = readBusyTime();
  const processesBefore = readProcesses();
  return () => {
    const elapsedMs = performance.now() - startedAt;
    const systemAfter = readBusyTime();
    const processesAfter = readProcesses();
    const root = getRoot();
    const { program, agents } = root
      ? programProcesses(processesAfter, root, options)
      : { program: [], agents: [] };
    const bench = processesAfter.filter((entry) => entry.pid === process.pid);
    for (const entry of [...program, ...agents]) entry.cores = cpuSince(processesBefore, [entry], 'exactCpuMs') / elapsedMs;
    const ownTicksMs = cpuSince(processesBefore, [...program, ...agents, ...bench], 'cpuMs');
    const busyMs = systemAfter.busyMs - systemBefore.busyMs;
    const wholeComputerMs = elapsedMs * os.cpus().length;
    return {
      programBytes: totalBytes(program),
      agentBytes: totalBytes(agents),
      programCount: program.length,
      agentCount: agents.length,
      /** What the memory is made of, by what each process is. */
      programParts: partsByKind(program, (entry) => kindOfProcess(entry.name, commandLineOf(entry.pid))),
      agentParts: partsByKind(agents, (entry) => entry.name),
      /** Of one processor core, so 200 is two busy cores. */
      programCorePercent: (cpuSince(processesBefore, program, 'exactCpuMs') / elapsedMs) * 100,
      agentCorePercent: (cpuSince(processesBefore, agents, 'exactCpuMs') / elapsedMs) * 100,
      /** Of the program's first process alone, which has its window. */
      rootCorePercent: (cpuSince(processesBefore, program.filter((entry) => entry.pid === root?.pid), 'exactCpuMs') / elapsedMs) * 100,
      /** Of the whole computer. */
      outsidePercent: Math.max(0, ((busyMs - ownTicksMs) / wholeComputerMs) * 100),
    };
  };
}

/**
 * Wait until everything else uses less than `percent` of the whole computer, for a second in a row. After
 * `timeoutMs` it goes on all the same, and the share is in the table either way.
 */
export async function waitForQuiet(percent, { timeoutMs = 60_000 } = {}) {
  const deadline = Date.now() + timeoutMs;
  for (let quiet = 0; quiet < 4 && Date.now() < deadline;) {
    const end = startWindow(() => null, { agentHosts: [], coreExecutable: null });
    await sleep(250);
    quiet = end().outsidePercent < percent ? quiet + 1 : 0;
  }
}

/** End what is left of a program, each process only while it is still the one that was recorded. */
export function endProcesses(recorded) {
  const current = new Map(readProcesses().map((entry) => [entry.pid, entry]));
  const ended = [];
  for (const entry of recorded) {
    if (current.get(entry.pid)?.startedAt !== entry.startedAt) continue;
    try {
      process.kill(entry.pid, 'SIGKILL');
      ended.push(entry);
    } catch {
      // It ended between the list and the call.
    }
  }
  return ended;
}

/** The process that owns the window in front, or 0. */
export function foregroundPid() {
  if (isLinux) return 0;
  const { foregroundWindow, windowProcess } = api();
  const owner = [0];
  const handle = foregroundWindow();
  if (Number(handle) === 0) return 0;
  windowProcess(handle, owner);
  return owner[0];
}

/** The handle of the window in front, or 0 while none is. */
export const frontHandle = () => Number(api().foregroundWindow());

/** Whether a window is still there, whether it is on the screen or the taskbar, and whether it is minimized. */
export function stateOf(handle) {
  const { isThere, isVisible, isMinimized } = api();
  return { isThere: isThere(handle) !== 0, isVisible: isVisible(handle) !== 0, isMinimized: isMinimized(handle) !== 0 };
}

/** Whose window this is and what it looks like. The program is named without its folder, which can have a person's name in it. */
export function describeWindow(handle) {
  const { windowProcess, className } = api();
  const owner = [0];
  windowProcess(handle, owner);
  // No class has a longer name.
  const name = Buffer.alloc(257 * 2);
  const length = className(handle, name, 257);
  return {
    handle, pid: owner[0], program: path.basename(executableOf(owner[0]) ?? 'an unknown program'), title: titleOf(handle), className: name.toString('utf16le', 0, length * 2), ...stateOf(handle),
  };
}

/** How many windows of a class, and of a size when one is given, are on the screen inside the windows of a process. */
export function shownInside(pid, className, size = null) {
  const { nextWindow, nextOfClass, windowProcess, isVisible, windowBox } = api();
  const owner = [0];
  const box = Buffer.alloc(16);
  const isOfSize = (handle) => size === null || (windowBox(handle, box)
    && Math.abs(box.readInt32LE(8) - box.readInt32LE(0) - size.width) <= 1 && Math.abs(box.readInt32LE(12) - box.readInt32LE(4) - size.height) <= 1);
  let shown = 0;
  for (let handle = nextWindow(0, 0, 0, 0); Number(handle) !== 0; handle = nextWindow(0, handle, 0, 0)) {
    windowProcess(handle, owner);
    if (owner[0] !== pid) continue;
    for (let inside = nextOfClass(handle, 0, className, 0); Number(inside) !== 0; inside = nextOfClass(handle, inside, className, 0)) {
      if (isVisible(inside) && isOfSize(inside)) shown += 1;
    }
  }
  return shown;
}

/** The top windows of the processes that `isMeant` picks by their id. With a class only those of it, else only visible ones. */
export function windowsOf(isMeant, className = null) {
  const { nextWindow, nextOfClass, windowProcess, isVisible } = api();
  const next = (after) => (className === null ? nextWindow(0, after, 0, 0) : nextOfClass(0, after, className, 0));
  const owner = [0];
  const found = [];
  for (let handle = next(0); Number(handle) !== 0; handle = next(handle)) {
    windowProcess(handle, owner);
    if ((className !== null || isVisible(handle)) && isMeant(owner[0])) found.push(handle);
  }
  return found;
}

/** Whether a process has a window on the screen that a person can see. A helper has no size. */
export function hasShownWindow(pid) {
  return windowsOf((owner) => owner === pid).some((handle) => {
    const box = Buffer.alloc(16);
    if (!api().windowBox(handle, box)) return false;
    return box.readInt32LE(8) - box.readInt32LE(0) > 200 && box.readInt32LE(12) - box.readInt32LE(4) > 200;
  });
}

/**
 * The windows of a process that stand by themselves. One without a title is a helper that nobody sees, and one that is not enabled
 * waits for the answer to a question of its own.
 */
export function windowStatesOf(pid) {
  const { nextWindow, windowProcess, isVisible, isMinimized, isEnabled, titleLength } = api();
  const owner = [0];
  const found = [];
  for (let handle = nextWindow(0, 0, 0, 0); Number(handle) !== 0; handle = nextWindow(0, handle, 0, 0)) {
    windowProcess(handle, owner);
    if (owner[0] !== pid) continue;
    found.push({ handle, isVisible: isVisible(handle) !== 0, isMinimized: isMinimized(handle) !== 0, isEnabled: isEnabled(handle) !== 0, hasTitle: titleLength(handle) > 0 });
  }
  return found;
}

/** Where the inside of a window begins on the screen. The page of a browser may count the unseen border around it too. */
export function insideOf({ handle }) {
  const corner = Buffer.alloc(8);
  if (!api().toScreen(handle, corner)) throw new Error(`Windows does not say where the window ${handle} is`);
  return [corner.readInt32LE(0), corner.readInt32LE(4)];
}

/** What the title bar and the taskbar say of a window. */
export function titleOf(handle) {
  const { title, titleLength } = api();
  // With the zero at its end.
  const text = Buffer.alloc((titleLength(handle) + 1) * 2);
  return text.toString('utf16le', 0, title(handle, text, text.length / 2) * 2);
}

/** Sends a message to one window and gives back its answer, or null when it does not answer in time. */
export function sendToWindow(handle, message, given, { timeoutMs = 10_000 } = {}) {
  // These stand for no window and for every window of this computer.
  if ([0, -1, 0xffff].includes(Number(handle))) throw new Error(`${handle} is not one window`);
  const answer = [0];
  return Number(api().sendMessage(handle, message, given, 0, 0, timeoutMs, answer)) === 0 ? null : Number(answer[0]);
}

/** What `taskkill` without `/F` does: every top window of a process, hidden ones too, is asked to close. */
export function askToClose(pid) {
  const all = windowStatesOf(pid);
  for (const { handle } of all) sendToWindow(handle, WM_CLOSE, 0);
  return all.length;
}

/** Brings a minimized window back to its size, without giving it the keyboard. */
export function restoreWithoutFocus({ handle }) {
  api().showWindow(handle, SHOW_WITHOUT_FOCUS);
}

/** Where a window lies on the screen, with the unseen border around it. */
export function placeOf({ handle }) {
  const box = Buffer.alloc(16);
  if (!api().windowBox(handle, box)) throw new Error('the window has no place');
  const [x, y] = [box.readInt32LE(0), box.readInt32LE(4)];
  return { x, y, width: box.readInt32LE(8) - x, height: box.readInt32LE(12) - y };
}

/** Says that a picture goes from top to bottom, in 32 bits. */
function headerOf(width, height) {
  const header = Buffer.alloc(40);
  header.writeUInt32LE(40, 0);
  header.writeInt32LE(width, 4);
  header.writeInt32LE(-height, 8);
  header.writeUInt16LE(1, 12);
  header.writeUInt16LE(32, 14);
  return header;
}

/**
 * The red, green and blue that our window has below its page, after Windows had the page's window painted again. The browser's own
 * picture covers them, so a person sees them only before there is one.
 */
export function colorBelowPage(window) {
  const { nextOfClass, paintAgain, screenContext, releaseContext, colorAt } = api();
  let page = window;
  for (const className of ['AppChromiumPane', 'CefBrowserWindow', 'Chrome_WidgetWin_1']) {
    page = nextOfClass(page, 0, className, 0);
    if (Number(page) === 0) throw new Error(`the window has no ${className}`);
  }
  paintAgain(page, 0, 0, ALL_AT_ONCE);
  const context = screenContext(page);
  const color = colorAt(context, 200, 200);
  releaseContext(page, context);
  if (color === NO_COLOR) throw new Error('the color below the page cannot be read');
  return [color & 0xff, (color >> 8) & 0xff, (color >> 16) & 0xff];
}

/** What a window shows, also behind others: its pixels in rows from the top, each as blue, green, red and one that says nothing. */
export function pictureOf({ handle }) {
  const { paintWindow, screenContext, releaseContext, pictureContext, deleteContext, picture, select, deleteObject, pixelsOf } = api();
  const { width, height } = placeOf({ handle });
  const header = headerOf(width, height);
  const pixels = Buffer.alloc(width * height * 4);
  const screen = screenContext(0);
  const context = pictureContext(screen);
  const painted = picture(screen, width, height);
  try {
    const before = select(context, painted);
    const isPainted = paintWindow(handle, context, WITH_ITS_WEB_PAGE);
    select(context, before);
    if (!isPainted || !pixelsOf(context, painted, 0, height, pixels, header, 0)) throw new Error('the window cannot be read');
  } finally {
    deleteObject(painted);
    deleteContext(context);
    releaseContext(0, screen);
  }
  return { width, height, pixels };
}

/**
 * Looks at the whole screen again and again. Each look gives one pixel of `step` in both directions, in rows from the top, as `pictureOf`
 * gives them. That takes a few milliseconds, so a start can be watched with it.
 */
export function watchTheScreen(step) {
  const { screenContext, releaseContext, deviceCapability, pictureContext, deleteContext, picture, select, deleteObject, pixelsOf, stretchMode, stretch } = api();
  const screen = screenContext(0);
  const [fullWidth, fullHeight] = [DISPLAY_WIDTH, DISPLAY_HEIGHT].map((which) => deviceCapability(screen, which));
  const [width, height] = [fullWidth, fullHeight].map((size) => Math.floor(size / step));
  const header = headerOf(width, height);
  const context = pictureContext(screen);
  const painted = picture(screen, width, height);
  stretchMode(context, LEAVE_PIXELS_OUT);
  const look = () => {
    const pixels = Buffer.alloc(width * height * 4);
    const before = select(context, painted);
    const isCopied = stretch(context, 0, 0, width, height, screen, 0, 0, width * step, height * step, COPY_PIXELS);
    select(context, before);
    if (!isCopied || !pixelsOf(context, painted, 0, height, pixels, header, 0)) throw new Error('the screen cannot be read');
    return pixels;
  };
  const close = () => {
    deleteObject(painted);
    deleteContext(context);
    releaseContext(0, screen);
  };
  return { width, height, step, look, close };
}

/** How many bytes Windows has read from the disks since it started, for files that were not in memory. */
export function bytesFromDisk() {
  const answer = Buffer.alloc(1024);
  const status = api().listProcesses(SYSTEM_PERFORMANCE_INFORMATION, answer, answer.length, [0]);
  if (status !== 0) throw new Error(`Windows does not say what it read (0x${status.toString(16)})`);
  // The number of pages is the 13th of the small numbers, after four large ones.
  return answer.readUInt32LE(80) * PAGE_BYTES;
}

/** How many colors the middle of a window has, also behind others. One that painted nothing has one. */
export function colorsInTheMiddle(window) {
  const { width, height, pixels } = pictureOf(window);
  const colors = new Set();
  for (let row = Math.floor(height / 4); row < (height * 3) / 4; row += 1) {
    for (let column = Math.floor(width / 4); column < (width * 3) / 4; column += 1) colors.add(pixels.readUInt32LE((row * width + column) * 4));
  }
  return colors.size;
}

/** Put a process's visible windows behind all others, without giving them the keyboard. */
export function sendWindowsToBack(pids) {
  if (isLinux) return 0;
  const { nextWindow, windowProcess, isVisible, setWindowPosition } = api();
  const owner = [0];
  const found = [];
  for (let handle = nextWindow(0, 0, 0, 0); Number(handle) !== 0; handle = nextWindow(0, handle, 0, 0)) {
    windowProcess(handle, owner);
    if (pids.includes(owner[0]) && isVisible(handle)) found.push(handle);
  }
  for (const handle of found) setWindowPosition(handle, HWND_BOTTOM, 0, 0, 0, 0, MOVE_ONLY_IN_DEPTH);
  return found.length;
}

/** Moves and sizes a window, as a person does by its edges. It keeps its depth and gets no keyboard. The numbers are pixels of the screen. */
export function placeWindow({ handle }, { x, y, width, height }) {
  if (!api().setWindowPosition(handle, 0, x, y, width, height, KEEP_ITS_DEPTH)) throw new Error('Windows did not move the window');
}

/** Minimize the visible windows of a process, or bring them back, without giving any the keyboard. */
export function minimizeWindows(pid, isMinimized) {
  const { nextWindow, windowProcess, isVisible, showWindow } = api();
  const owner = [0];
  const found = [];
  for (let handle = nextWindow(0, 0, 0, 0); Number(handle) !== 0; handle = nextWindow(0, handle, 0, 0)) {
    windowProcess(handle, owner);
    if (owner[0] === pid && isVisible(handle)) found.push(handle);
  }
  for (const handle of found) showWindow(handle, isMinimized ? MINIMIZE : RESTORE);
  return found.length;
}

/** The main display's refresh rate per second. The display of the container is not there, and Chromium takes 60 for it. */
export function displayRefreshRate() {
  if (isLinux) return 60;
  const { screenContext, releaseContext, deviceCapability } = api();
  const context = screenContext(0);
  try {
    return deviceCapability(context, DISPLAY_REFRESH);
  } finally {
    releaseContext(0, context);
  }
}
