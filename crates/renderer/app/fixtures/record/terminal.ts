// A pane's terminal: its colors, what it does about its size, and the files dropped on it.
import { Terminal } from '@xterm/headless';
import { play, replaceGlobals, type Step } from '../../../hooks/fixtures/record/page';
import { mount } from '../../../hooks/fixtures/record/hooks';
import {
  buildTerminalTheme, isPtyEchoDeferredToReplaySettle, isSessionSwapWithoutRemount, resolvePtyEchoReassert, resolveReplayWidthAction, resolveTerminalBackground,
  resolveTerminalForeground, TERMINAL_DEFAULT_COLORS, type PtyEchoReassertInput, type PtyEchoSkipReason, type ReplayWidthInput,
} from '../../../../../src/renderer/hooks/useTerminal';
import { useTerminalFileDrop } from '../../../../../src/renderer/hooks/useTerminalFileDrop';
import { resolvePanelResizeAction, resolveRefitTimerAction, shouldObserverScheduleRefit, useTerminalRefit } from '../../../../../src/renderer/hooks/useTerminalRefit';
import { useSessionStore } from '../../../../../src/renderer/stores/session-store';
import { useToastStore } from '../../../../../src/renderer/stores/toast-store';
import { runTerminalLayoutChange } from '../../../../../src/renderer/utils/terminal-layout-transition';
import { beginManagerResize, type ManagerResizeGesture } from '../../../../../src/renderer/window-manager/terminal/manager-resize-gate';
import type { PastedImageCapability, TerminalColorOverrides } from '../../../../../src/shared/types';

const wait = (milliseconds: number): Step => ['wait', milliseconds];
const both = [false, true];

// The size of a pane.
interface Pane { enabled?: boolean; defer?: boolean; immediate?: boolean; settles?: boolean; there?: boolean }

class FakeElement {
  offsetWidth = 100;
  offsetHeight = 100;
  isConnected = true;
  dataset = {};
  constructor(readonly inside: unknown[] = []) {}
  contains(other: unknown): boolean { return other === this || this.inside.includes(other); }
  querySelectorAll(): unknown[] { return []; }
  getAttribute(): null { return null; }
}

function refit(first: Pane, steps: Step[]): Promise<unknown[]> {
  return play(steps, (scene) => {
    const pane = new FakeElement();
    const scope = new FakeElement([pane]);
    let resized: Array<() => void> = [];
    replaceGlobals({
      HTMLElement: FakeElement,
      ResizeObserver: class {
        constructor(private readonly run: () => void) {}
        observe(): void { resized.push(this.run); }
        disconnect(): void { resized = resized.filter((known) => known !== this.run); }
      },
    });
    const terminalRef: { current: HTMLDivElement | null } = { current: null };
    const initializedRef = { current: true };
    const fit = (): void => scene.note('fits');
    const flushResize = (): void => scene.note('flushes');
    const settled = (): void => scene.note('settled');
    const use = (props: Pane): void => {
      terminalRef.current = props.there === false ? null : pane as unknown as HTMLDivElement;
      useTerminalRefit({ terminalRef, initializedRef, fit, flushResize, enabled: props.enabled, deferContainerResize: props.defer, immediatePanelResize: props.immediate, onDeferredResizeSettled: props.settles ? settled : undefined });
    };
    let mounted: ReturnType<typeof mount<Pane, void>> | undefined;
    let gesture: ManagerResizeGesture | undefined;
    return {
      mount: () => { mounted = mount(use, first); },
      props: (props: Pane) => { mounted?.update(props); },
      unmount: () => { mounted?.unmount(); },
      observed: () => { for (const run of [...resized]) run(); },
      panel: () => { scene.dispatch('terminal-panel-resize'); },
      initialized: (is: boolean) => { initializedRef.current = is; },
      size: (width: number, height: number) => { pane.offsetWidth = width; pane.offsetHeight = height; },
      drag: () => { gesture = beginManagerResize('test', 1, () => undefined); },
      release: () => { gesture?.end(); },
      landing: () => { runTerminalLayoutChange(scope as unknown as HTMLElement, () => undefined); },
    };
  });
}

const [go, observed, panel, unmount, drag, release, landing]: Step[] = [['mount'], ['observed'], ['panel'], ['unmount'], ['drag'], ['release'], ['landing']];
const size = (width: number, height: number): Step => ['size', width, height];
const refits: Array<[Pane, Step[]]> = [
  [{}, [go, observed, wait(199), observed, wait(199), wait(1), panel, wait(49), wait(1), panel, observed, wait(60), wait(200), observed, panel, wait(50), wait(300), observed, unmount, wait(1000), observed, panel, wait(1000)]],
  [{}, [go, ['initialized', false], observed, panel, wait(500), ['initialized', true], observed, ['initialized', false], wait(200), ['initialized', true], size(0, 100), observed, wait(200), size(100, 0), panel, wait(50), size(1, 1), panel, wait(50)]],
  // An edge that is dragged as the wait ends, and one that was dragged already.
  [{}, [go, observed, wait(100), drag, wait(100), wait(200), release, wait(199), wait(1), drag, observed, wait(300), panel, wait(50), release, wait(300), observed, wait(50), drag, wait(150), ['initialized', false], wait(400), release, wait(400)]],
  [{}, [go, landing, observed, panel, observed, size(0, 0), observed, panel, ['initialized', false], observed, panel, ['initialized', true], size(10, 10), wait(900), observed, wait(200), panel, landing, observed, wait(300)]],
  [{ defer: true, settles: true }, [go, observed, wait(300), panel, wait(0), wait(700), panel, wait(799), wait(1), panel, ['initialized', false], wait(800), panel, wait(800), ['initialized', true], wait(800), panel, landing, observed, panel, wait(1200), panel, unmount, wait(1000)]],
  [{ defer: true }, [go, panel, wait(1000)]],
  [{ immediate: true }, [go, panel, observed, panel, wait(300), size(0, 0), panel, ['initialized', false], panel, ['initialized', true], observed, wait(200)]],
  [{ immediate: true, defer: true, settles: true }, [go, observed, panel, wait(1000)]],
  [{ enabled: false }, [go, observed, panel, wait(300), ['props', {}], observed, panel, wait(300), observed, ['props', { enabled: false }], wait(300), observed]],
  [{ there: false }, [go, observed, panel, wait(300)]],
  [{ defer: true, settles: true }, [go, panel, ['props', { settles: true }], wait(1000), observed, ['props', { settles: true }], wait(200), observed, wait(100), ['props', { immediate: true, settles: true }], wait(200), panel]],
];

// Files dropped on a terminal.
interface Target { session?: string | null; shell?: string; capability?: PastedImageCapability; takes?: boolean }
interface Dropped { name: string; type?: string; path: string; unreadable?: boolean }

function fileDrop(first: Target, steps: Step[]): Promise<unknown[]> {
  return play(steps, (scene) => {
    const main = (window as unknown as { electronAPI: Record<string, Record<string, (...values: unknown[]) => unknown>> }).electronAPI;
    replaceGlobals({
      electronAPI: new Proxy({}, {
        get: (_target, name) => {
          if (name === 'webUtils') return { getPathForFile: (file: Dropped) => file.path };
          if (name === 'clipboard') return { saveImage: (bytes: Uint8Array) => main.clipboard.saveImage(Buffer.from(bytes).toString('base64')) };
          return main[String(name)];
        },
      }),
      createImageBitmap: async (file: Dropped) => {
        if (file.unreadable) throw new Error('The source image could not be decoded.');
        return { width: 10, height: 10, close: () => undefined, file };
      },
      OffscreenCanvas: class {
        private drawn = '';
        getContext(): object { return { drawImage: (bitmap: { file: Dropped }) => { this.drawn = bitmap.file.name; } }; }
        async convertToBlob(): Promise<object> { return { arrayBuffer: async () => new TextEncoder().encode(this.drawn).buffer }; }
      },
    });
    useSessionStore.setState({ sessionActivity: {} });
    useToastStore.setState({
      addToast: (toast: object) => {
        const { reported, ...plain } = toast as { reported?: boolean; variant: string };
        scene.note('toast', { ...plain, ...(plain.variant === 'error' ? { reported: reported === true } : {}) });
        return 'toast';
      },
    });
    let mounted: ReturnType<typeof mount<Target, ReturnType<typeof useTerminalFileDrop>>> | undefined;
    const use = (props: Target) => useTerminalFileDrop(
      props.session === undefined ? 's1' : props.session,
      () => scene.note('focuses', props.shell ?? null),
      (text) => { scene.note('pastes', text); return props.takes !== false; },
      props.shell, props.capability,
    );
    const event = (more: object = {}) => ({ preventDefault: () => scene.note('prevented'), ...more }) as never;
    return {
      mount: () => { mounted = mount(use, first); },
      props: (props: Target) => { mounted?.update(props); },
      result: () => { const result = mounted?.result(); scene.note('result', result?.fileDragActive, result?.hoveringOverlay); },
      page: (name: string, types: string[] | null) => { scene.send(name, { dataTransfer: types && { types } }); },
      enter: () => { mounted?.result().handleOverlayDragEnter(event()); },
      leave: () => { mounted?.result().handleOverlayDragLeave(); },
      over: () => {
        const dataTransfer = { dropEffect: 'none' };
        mounted?.result().handleOverlayDragOver(event({ dataTransfer }));
        scene.note('effect', dataTransfer.dropEffect);
      },
      drop: (...files: Dropped[]) => { mounted?.result().handleOverlayDrop(event({ dataTransfer: { files: files.map((file) => ({ type: '', ...file })) } })); },
      activity: (session: string, activity: string) => { useSessionStore.setState((state) => ({ sessionActivity: { ...state.sessionActivity, [session]: activity as never } })); },
      unmount: () => { mounted?.unmount(); },
    };
  });
}

const result: Step = ['result'];
const claude: PastedImageCapability = { pastedImageNativeExtensions: ['png', 'jpg', 'jpeg', 'gif', 'webp'], pastedImageReferenceTemplate: 'Read this image: {path} ' };
const file = (name: string, more: Partial<Dropped> = {}): Dropped => ({ name, path: `C:\\my files\\${name}`, ...more });
const drop = (...files: Dropped[]): Step => ['drop', ...files];
const here: Step = ['answer', 'sessions.copyFileToHost', null];
const onHost = (path: string, shellName: string): Step => ['answer', 'sessions.copyFileToHost', { path, shellName }];
const saved = (path: string | null): Step => ['answer', 'clipboard.saveImage', path];
const drops: Array<[Target, Step[]]> = [
  [{}, [go, result, ['page', 'dragenter', ['text/plain']], result, ['page', 'dragenter', null], ['page', 'dragenter', ['Files']], result, ['page', 'dragenter', ['text/plain', 'Files']], ['page', 'dragleave', null], result, ['page', 'dragleave', null], result,
    ['page', 'dragleave', null], ['page', 'dragenter', ['Files']], result, ['page', 'dragend', null], result, ['page', 'dragenter', ['Files']], ['page', 'dragenter', ['Files']], ['page', 'drop', null], result, ['page', 'dragenter', ['Files']], result, ['unmount'], ['page', 'dragleave', null]]],
  [{}, [go, ['enter'], result, ['enter'], ['over'], ['leave'], result, ['leave'], result, ['leave'], ['enter'], result, ['page', 'dragenter', ['Files']], result, drop(), result, ['enter'], result]],
  [{}, [go, drop(file('a.txt')), here, drop({ name: 'plain', path: '/tmp/plain' }), here, drop(file('a.txt'), file('b c.txt'), { name: 'gone', path: '' }), here, here, drop({ name: 'gone', path: '' })]],
  // One drop after the other, however long the first one takes.
  [{ shell: 'bash' }, [go, drop(file('one.txt')), ['props', { shell: 'powershell', session: 's2' }], drop(file("it's.txt")), ['props', { session: null }], drop(file('none.txt')), ['props', { session: '' }], drop(file('none.txt')), ['unmount'], here, here]],
  [{ shell: 'powershell' }, [go, drop(file('one.txt'), file('two.txt')), onHost('/home/dev/my one.txt', 'bash'), ['fail', 'sessions.copyFileToHost', 'No room on the host'], drop(file('three.txt')), onHost('/home/dev/three.txt', 'bash')]],
  [{ takes: false }, [go, drop(file('a.txt')), here]],
  [{}, [go, ['activity', 's1', 'permission'], ['enter'], drop(file('a.txt')), result, ['activity', 's1', 'idle'], drop(file('a.txt')), ['activity', 's1', 'permission'], here, ['activity', 's1', 'thinking'], ['activity', 's2', 'permission'], drop(file('b.txt')), here]],
  [{ capability: claude, shell: 'powershell' }, [go, drop(file('shot.png')), here, drop(file('shot.PNG'), file('note.txt')), here, here, drop(file('a.bmp')), saved('C:\\saved\\a.png'), here, drop(file('noname', { type: 'image/bmp' })), saved('C:\\saved pictures\\b.png'), here]],
  // A picture that cannot be made a PNG goes as it is.
  [{ capability: claude }, [go, drop(file('a.bmp', { unreadable: true })), here, drop(file('b.svg')), saved(null), here, drop(file('c.bmp')), ['fail', 'clipboard.saveImage', 'The disk is full'], here, drop(file('d.bmp')), saved('C:\\saved\\d.png'), onHost('/tmp/d.png', 'zsh')]],
  [{ capability: { pastedImageReferenceTemplate: 'Look at {path}' } }, [go, drop(file('a.bmp')), here, drop(file('b.jpeg'), file('png'), file('c.jpg.txt')), here, here, here]],
  [{ capability: { pastedImageNativeExtensions: ['jpg'] } }, [go, drop(file('a.bmp')), here]],
];

// The rules.
const echo: PtyEchoReassertInput = { echoedCols: 80, echoedRows: 24, ownCols: 120, ownRows: 40, origin: 'desktop', replayPending: false, parked: false, ownResizePending: false, previousAttempts: null, lastRefusalAt: null, now: 100_000 };
const signature = '80x24<-120x40';
const attempts = (count: number, lastScheduledAt: number, of = signature) => ({ previousAttempts: { signature: of, count, lastScheduledAt } });
const blocked = { replayPending: true, parked: true, ownResizePending: true, lastRefusalAt: 99_000, ...attempts(2, 99_000) };
const echoes: Array<Partial<PtyEchoReassertInput>> = [
  {}, { origin: 'spawn' }, { origin: 'mobile' }, { origin: 'park' }, { echoedCols: 120, echoedRows: 40 }, { echoedCols: 120 }, { echoedRows: 40 },
  { ...blocked, echoedCols: 120, echoedRows: 40, origin: 'mobile' }, { ...blocked, origin: 'mobile' }, blocked, { ...blocked, lastRefusalAt: 90_001 }, { ...blocked, lastRefusalAt: 90_000 }, { ...blocked, lastRefusalAt: null, parked: false },
  { ...blocked, lastRefusalAt: null, parked: false, replayPending: false }, attempts(1, 99_000), attempts(2, 99_000), attempts(3, 90_001), attempts(2, 90_000), attempts(2, 99_000, '80x24<-120x41'),
];
const reasons: PtyEchoSkipReason[] = ['in-sync', 'foreign-hold', 'refused-hold', 'parked', 'replay-in-flight', 'own-resize-pending', 'attempt-cap'];
const widths: ReplayWidthInput[] = [null, 191, 210].flatMap((colsAtWrite) => [null, 210].flatMap((colsNow) => both.flatMap((altScreen) => [0, 1, 2].map((attempts) => ({ colsAtWrite, colsNow, altScreen, attempts })))));
const colors: Array<TerminalColorOverrides | null> = [null, {}, { background: '', foreground: '', cursor: '' }, { background: '#123456' }, { foreground: '#abcdef' }, { cursor: '#fedcba' }, { background: 'tomato', foreground: 'rgb(1, 2, 3)', cursor: '#12345678' }];
const pairs = both.flatMap((left) => both.map((right): [boolean, boolean] => [left, right]));

// What a program's screens leave behind while a pane shows a whole conversation. A pane drops the lines that a
// screen was drawn over at the moment xterm tells of the other one, so what is printed after it has to stay.
function switches(chunks: string[]): object {
  const terminal = new Terminal({ cols: 20, rows: 4, scrollback: 50, allowProposedApi: true, logLevel: 'off' });
  const told: unknown[] = [];
  const text = (): string[] => {
    const { active } = terminal.buffer;
    return Array.from({ length: active.length }, (_, row) => active.getLine(row)?.translateToString(true) ?? '');
  };
  terminal.buffer.onBufferChange((buffer) => {
    terminal.options.scrollback = 0;
    terminal.options.scrollback = 50;
    told.push([buffer.type, text()]);
  });
  const core = (terminal as unknown as { _core: { writeSync(text: string): void } })._core;
  for (const chunk of chunks) core.writeSync(chunk);
  return { told, type: terminal.buffer.active.type, lines: text() };
}

const rows = (name: string, count: number): string => Array.from({ length: count }, (_, row) => `${name} ${row}\r\n`).join('');
const [shows, gives] = ['\x1b[?1049h', '\x1b[?1049l'];
const switched: string[][] = [
  ['plain', rows('text', 7)],
  [`${rows('before', 7)}${shows}agent${gives}${rows('after', 9)}`],
  [shows, `${rows('agent', 7)}${gives}${rows('whole', 12)}`],
  [`${shows}${gives}${shows}${gives}${rows('after', 6)}`],
  // A code in two pieces, and in many.
  [`${rows('before', 6)}\x1b[?10`, '49hagent\x1b', '[?1049', `l${rows('after', 8)}`],
  [...`${rows('a', 5)}${shows}b${gives}${rows('c', 6)}`],
  // The older codes, more than one in a code, and one that is among others.
  [`${rows('a', 6)}\x1b[?47hb\x1b[?47l${rows('c', 6)}\x1b[?1047hd\x1b[?1047l${rows('e', 6)}`],
  [`${rows('a', 6)}\x1b[?25;1049;2004hb\x1b[?2004;1049l${rows('c', 6)}`, `\x1b[?01049hd\x1b[?1049;25l${rows('e', 6)}`],
  // The one character that begins a code, a control character inside of one, and what ends one.
  [`${rows('a', 6)}\x9b?1049hb\x9b?1049l${rows('c', 6)}`],
  [`${rows('a', 6)}\x1b[?10\r49hb\x1b[?\x00104\x7f9l${rows('c', 6)}`],
  [`${rows('a', 6)}\x1b[?1049\x18h\x1b[?104\x1a9h\x1b[?10\x1b[?1049hb\x1b[?1049\x1b[?1049l${rows('c', 6)}`],
  // Codes that look like it.
  [`${rows('a', 6)}\x1b[1049h\x1b[?10490h\x1b[?1049$p\x1b[?2026hframe\x1b[?2026l\x1b[?1048h${rows('c', 6)}`],
  // The program resets the terminal, on either screen.
  [`${rows('a', 6)}\x1bc${rows('b', 6)}`, `${shows}c\x1bc${rows('d', 6)}`, '\x1b', `c${rows('e', 6)}`],
  [`${rows('\u{1f642}\u4e2d', 6)}${shows}\u4e2d${gives}${rows('\u00e9', 6)}`],
];

export default {
  'screen-switches': { call: switches, inputs: switched.map((chunks): [string[]] => [chunks]) },
  'terminal-theme': { call: (colors: TerminalColorOverrides | null) => [resolveTerminalBackground(colors ?? undefined), resolveTerminalForeground(colors ?? undefined), buildTerminalTheme(colors ?? undefined), TERMINAL_DEFAULT_COLORS], inputs: colors.map((one): [typeof one] => [one]) },
  'terminal-session-swap': { call: isSessionSwapWithoutRemount, inputs: [null, 'a', 'b'].flatMap((before) => [null, 'a', 'b'].flatMap((after) => both.map((isLive): [string | null, string | null, boolean] => [before, after, isLive]))) },
  'pty-echo': { call: resolvePtyEchoReassert, inputs: echoes.map((more): [PtyEchoReassertInput] => [{ ...echo, ...more }]) },
  'pty-echo-deferred': { call: () => reasons.filter(isPtyEchoDeferredToReplaySettle), inputs: [[]] as Array<[]> },
  'replay-width': { call: resolveReplayWidthAction, inputs: widths.map((width): [ReplayWidthInput] => [width]) },
  'refit-rules': { call: (left: boolean, right: boolean) => [shouldObserverScheduleRefit(left, right), resolveRefitTimerAction(left, right), both.map((inLanding) => resolvePanelResizeAction(left, right, inLanding)), resolvePanelResizeAction(left, right)], inputs: pairs },
  'terminal-refit': { call: refit, inputs: refits },
  'terminal-file-drop': { call: fileDrop, inputs: drops },
};
