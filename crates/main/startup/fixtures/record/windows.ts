// The app's windows, the windows its pages ask for, and the menus of a right click.
import fs from 'node:fs';
import path from 'node:path';
import { rendererNameForReporting } from '../../../../../src/main/analytics/renderer-classification';
import { PATHS } from '../../../../../src/main/config/paths';
import { isEmbeddedBrowserPermissionAllowed, isFirstPartyPermissionAllowed } from '../../../../../src/main/permission-policy';
import { showTextContextMenu } from '../../../../../src/main/text-context-menu';
import {
  createExternalWindowOpenHandler, createWebviewWindowOpenHandler, hardenWebviewPopupWindow, popupBoundsFromFeatures, popupShortcutForInput,
  popupWindowTitleForUrl,
} from '../../../../../src/main/window-open-policy';
import {
  applyDevTaskbarIdentity, computeWindowTitle, resolveBackgroundColor, resolveIconPath, resolvePopOutBounds, resolveWindowBounds, savePopOutBounds,
} from '../../../../../src/main/window-utils';
import { provideElectron } from './electron';

interface Place { x: number; y: number; width: number; height: number }

function writeSettings(text: string | null): void {
  if (text === null) {
    fs.rmSync(PATHS.configFile, { force: true });
    return;
  }
  fs.mkdirSync(path.dirname(PATHS.configFile), { recursive: true });
  fs.writeFileSync(PATHS.configFile, text);
}

function background(settings: string | null, shouldUseDarkColors: boolean): string {
  provideElectron({ nativeTheme: { shouldUseDarkColors } });
  writeSettings(settings);
  const color = resolveBackgroundColor();
  writeSettings(null);
  return color;
}

function savedBounds(settings: string | null, displays: Place[]): unknown {
  provideElectron({ screen: { getAllDisplays: () => displays.map((bounds) => ({ bounds })) } });
  writeSettings(settings);
  const bounds = [resolveWindowBounds(), resolvePopOutBounds('changes')];
  writeSettings(null);
  return bounds;
}

function title(label: string, cwd: string | null, preview: string | null, number: number | null): unknown {
  const asked: string[] = [];
  const text = computeWindowTitle(label, cwd, () => { asked.push('title'); return preview; }, () => { asked.push('number'); return number; });
  return { title: text, asked };
}

function files(isPackaged: boolean): unknown {
  provideElectron({ app: { isPackaged, getAppPath: () => '/mock/app' } });
  Object.defineProperty(process, 'resourcesPath', { value: '/res', configurable: true });
  let identity = false;
  applyDevTaskbarIdentity({ setAppDetails: () => { identity = true; } } as never);
  return { icon: resolveIconPath().replaceAll('\\', '/'), identity };
}

function savePlace(state: string, settings: Record<string, unknown>): unknown {
  provideElectron({ screen: { getDisplayMatching: () => ({ id: 7 }) } });
  let saved: unknown = null;
  const window = {
    isDestroyed: () => state === 'destroyed',
    isMinimized: () => state === 'minimized',
    isMaximized: () => state === 'maximized',
    getBounds: () => ({ x: 200, y: 300, width: 1000, height: 750 }),
  };
  savePopOutBounds('changes', window as never, { load: () => settings, save: (change: unknown) => { saved = change; } } as never);
  return saved;
}

async function externalOpen(url: string): Promise<unknown> {
  const opened: string[] = [];
  const answer = createExternalWindowOpenHandler(async (target) => { opened.push(target); throw new Error('no browser'); })({ url });
  if (answer.action !== 'deny') throw new Error('the original never allows it');
  const before = opened.length;
  await new Promise((resolve) => { setImmediate(resolve); });
  return { before, opened };
}

function paneOpen(url: string, disposition: string, state: string): unknown {
  let granted = 0;
  const guestSession = { name: 'the session of the pane' };
  const parent = { isDestroyed: () => state === 'parent gone', getBounds: () => ({ x: 100, y: 50, width: 1600, height: 900 }) };
  const answer = createWebviewWindowOpenHandler({
    guestSession,
    resolveParentWindow: () => (state === 'no parent' ? null : parent),
    hasPopupBudget: () => state !== 'no budget',
    isAgentDriving: () => state === 'driving',
    onPopupGranted: () => { granted += 1; },
  } as never)({ url, disposition, features: 'width=600,height=700' } as never) as {
    action: string; outlivesOpener?: boolean; overrideBrowserWindowOptions?: Record<string, unknown>;
  };
  if (answer.action === 'deny') return { options: null, granted };
  const { parent: ownParent, webPreferences, ...options } = answer.overrideBrowserWindowOptions ?? {};
  const { session, ...preferences } = webPreferences as Record<string, unknown>;
  if (session !== guestSession || answer.outlivesOpener !== false) throw new Error('the popup has the session of the pane and ends with its opener');
  return { options: { ...(ownParent ? { parent: 3 } : {}), ...options, webPreferences: preferences }, granted };
}

function popupStory(openedUrl: string, steps: Array<[action: string, value: unknown]>): unknown {
  const log: unknown[] = [];
  const popups: Array<ReturnType<typeof makePopup>> = [];
  const base = nextId;
  nextId += 2;
  function makePopup(number: number) {
    const listeners: Record<string, Array<(...args: unknown[]) => void>> = {};
    const listen = (event: string, handler: (...args: unknown[]) => void): void => { (listeners[event] ??= []).push(handler); };
    const state = { url: '', zoom: 1, destroyed: false, open: null as null | ((details: unknown) => { action: string }) };
    const window = {
      number,
      isDestroyed: () => state.destroyed,
      setTitle: (text: string) => { log.push(['title', number, text]); },
      on: listen,
      webContents: {
        id: base + number,
        getURL: () => state.url,
        getZoomFactor: () => state.zoom,
        setZoomFactor: (factor: number) => { state.zoom = factor; log.push(['zoom', number, factor]); },
        reload: () => { log.push(['reload', number]); },
        setWindowOpenHandler: (handler: (details: unknown) => { action: string }) => { state.open = handler; },
        on: listen,
      },
    };
    return { state, window, emit: (event: string, ...args: unknown[]) => { for (const handler of listeners[event] ?? []) handler(...args); } };
  }
  popups.push(makePopup(1));
  hardenWebviewPopupWindow(popups[0].window as never, openedUrl, {
    guestSession: {},
    resolveParentWindow: () => null,
    hasPopupBudget: () => true,
    isAgentDriving: () => false,
    onPopupGranted: () => { log.push(['granted']); },
    onPopupOpened: (window: { number: number }) => { log.push(['opened', window.number]); },
    showSignInRefusalPrompt: (window: { number: number }, refusal: unknown) => { log.push(['refused', window.number, refusal]); },
  } as never);
  const preventDefault = (): void => { log.push(['prevented']); };
  for (const [action, value] of steps) {
    const popup = popups[popups.length - 1];
    if (action === 'go') popup.state.url = value as string;
    if (action === 'destroy') popup.state.destroyed = true;
    // The original refuses the page's title first. The port's caller does it, so the order is not compared.
    if (action === 'title') { popup.emit('page-title-updated', { preventDefault: () => {} }); preventDefault(); }
    if (action === 'navigate') popup.emit('did-navigate');
    if (action === 'navigate in page') popup.emit('did-navigate-in-page');
    if (action === 'will navigate') popup.emit('will-navigate', { preventDefault, url: value });
    if (action === 'wheel') popup.emit('zoom-changed', {}, value);
    if (action === 'key') popup.emit('before-input-event', { preventDefault }, value);
    if (action === 'open') log.push(['may open', popup.state.open?.({ url: value, features: '', disposition: 'new-window' }).action === 'allow']);
    if (action === 'child') {
      popups.push(makePopup(2));
      popup.emit('did-create-window', popups[1].window, { url: value });
    }
  }
  const marked = [1, 2].map((number) => rendererNameForReporting({ id: base + number, getType: () => 'window' } as never) === 'browser-guest');
  return { log, marked };
}
let nextId = 1000;

function textMenu(x: number, y: number, canPaste: boolean): unknown {
  const done: string[] = [];
  let menu: unknown[] = [];
  provideElectron({
    Menu: {
      buildFromTemplate: (template: Array<{ type?: string; label: string; accelerator: string; enabled?: boolean; click: () => void }>) => {
        menu = template.map((entry) => (entry.type === 'separator' ? 'separator' : [entry.label, entry.accelerator, entry.enabled ?? true]));
        for (const entry of template) entry.click?.();
        return { items: [], popup: () => {} };
      },
    },
  });
  showTextContextMenu({
    executeJavaScript: (script: string) => { done.push(script.replace(/\s+/g, ' ').trim()); },
    paste: () => { done.push('paste'); },
  } as never, { x, y, editFlags: { canPaste } } as never);
  return { menu, done };
}

const PLACE = { x: 100, y: 100, width: 1000, height: 750 };
const SCREEN = { x: 0, y: 0, width: 1920, height: 1080 };
const settings = (value: unknown): string => JSON.stringify(value);
const withPlace = (place: Record<string, unknown>, more: Record<string, unknown> = {}): string => settings({
  restoreWindowPosition: true, windowBounds: place, popOutBounds: { changes: { bounds: place, displayId: 1, maximized: false } }, ...more,
});
const WORKTREE = 'C:\\Users\\dev\\project\\.kangentic\\worktrees\\';

const key = (name: string, more: Record<string, unknown> = {}): Record<string, unknown> => ({
  type: 'keyDown', key: name, control: false, meta: false, alt: false, isComposing: false, ...more,
});
const KEYS = ['=', '+', '-', '0', 'r', 'R', 'F5', 'a', '1', 'f5', 'ArrowUp'];

export default {
  permissions: {
    call: (permission: string) => [isFirstPartyPermissionAllowed(permission), isEmbeddedBrowserPermissionAllowed(permission)],
    inputs: ['media', 'clipboard-read', 'clipboard-sanitized-write', 'local-fonts', 'geolocation', 'notifications', 'midi', 'midiSysex', 'pointerLock',
      'fullscreen', 'openExternal', 'window-management', 'hid', 'serial', 'usb', 'display-capture', 'idle-detection', 'storage-access', 'unknown', '',
      'Media'].map((permission) => [permission]),
  },
  'window-background': {
    call: background,
    files: {},
    inputs: [null, '', 'not json', 'null', '5', '[]', '{}', ...[
      { theme: 'ocean' }, { theme: 'light' }, { theme: 'nobody' }, { theme: null }, { theme: 7 }, { theme: '' },
      { theme: 'ocean', themeFollowsSystem: true, themeLight: 'sand', themeDark: 'moon' }, { themeFollowsSystem: true },
      { themeFollowsSystem: true, themeLight: 'moon', themeDark: 'sand' }, { themeFollowsSystem: true, themeLight: 'nobody', themeDark: 'nobody' },
      { theme: 'mint', themeFollowsSystem: null }, { theme: 'mint', themeFollowsSystem: 1 }, { theme: 'mint', themeFollowsSystem: false },
    ].map(settings)].flatMap((text) => [[text, true], [text, false]]),
  },
  'window-bounds': {
    call: savedBounds,
    files: {},
    inputs: [
      [null, [SCREEN]], ['not json', [SCREEN]], ['null', [SCREEN]], ['[]', [SCREEN]], ['{}', [SCREEN]],
      [withPlace(PLACE), [SCREEN]], [withPlace(PLACE), []],
      [withPlace(PLACE, { windowMaximized: true, popOutBounds: { changes: { bounds: PLACE, displayId: 1, maximized: true } } }), [SCREEN]],
      [withPlace(PLACE, { restoreWindowPosition: false }), [SCREEN]], [withPlace(PLACE, { restoreWindowPosition: undefined }), [SCREEN]],
      [withPlace(PLACE, { windowBounds: null, popOutBounds: null }), [SCREEN]], [withPlace(PLACE, { popOutBounds: { stats: { bounds: PLACE } } }), [SCREEN]],
      ...[[399, 750], [400, 300], [400, 299], [319, 750], [320, 240], [320, 239]].map(([width, height]) => [withPlace({ ...PLACE, width, height }), [SCREEN]]),
      ...[[1920, 0], [1919, 0], [-1000, 0], [-999, 0], [0, 1080], [0, 1079], [0, -750], [0, -749], [2500, 100]]
        .map(([x, y]) => [withPlace({ ...PLACE, x, y }), [SCREEN]]),
      [withPlace({ ...PLACE, x: 2500 }), [SCREEN, { x: 1920, y: 0, width: 1280, height: 1024 }]],
      [withPlace({ x: 100, y: 100, width: 1000 }), [SCREEN]], [withPlace({ ...PLACE, x: 100.5 }), [SCREEN]],
    ],
  },
  'window-title': {
    call: title,
    inputs: [
      ['Kangentic', null, null, null], ['Kangentic (dev)', 'C:\\Users\\dev\\project', 'A task', 5], ['Kangentic (dev)', `${WORKTREE}565`, null, null],
      ['Kangentic', `${WORKTREE}fix-it-0a1b2c3d`, null, null], ['Kangentic', `${WORKTREE}565`, 'Fix it (#565)', 7],
      ['Kangentic', `${WORKTREE}565`, '', 7], ['Kangentic', `${WORKTREE}spare_0a1b2c3d`, null, 0],
      ['Kangentic', '/home/dev/project/.kangentic/worktrees/42/packages/app', null, null], ['Kangentic', '/home/dev/.kangentic/worktrees/', 'x', 5],
      ['Kangentic', '/home/dev/.kangentic/worktrees//7', 'x', 5],
      ['Kangentic', '/a/.kangentic/worktrees/1/.kangentic/worktrees/2', null, null],
    ],
  },
  'window-files-win32': { call: files, platform: 'win32' as const, inputs: [[true], [false]] },
  'window-files-darwin': { call: files, platform: 'darwin' as const, inputs: [[true], [false]] },
  'window-files-linux': { call: files, platform: 'linux' as const, inputs: [[true], [false]] },
  'pop-out-bounds-save': {
    call: savePlace,
    inputs: ['', 'destroyed', 'minimized', 'maximized'].flatMap((state) => [
      {}, { popOutBounds: null }, { popOutBounds: { stats: { bounds: PLACE, displayId: 2, maximized: false } } },
      { theme: 'dark', popOutBounds: { changes: { bounds: PLACE, displayId: 1, maximized: false }, stats: { bounds: PLACE, displayId: 2, maximized: true } } },
    ].map((saved) => [state, saved])),
  },
  'external-window-open': {
    call: externalOpen,
    inputs: ['https://example.com/a', 'http://example.com', 'mailto:someone@example.com', 'file:///etc/passwd', 'javascript:alert(1)', 'about:blank', '',
      'not a url', 'HTTPS://EXAMPLE.COM'].map((url) => [url]),
  },
  'popup-title': {
    call: popupWindowTitleForUrl,
    inputs: ['https://accounts.google.com/o/oauth2', 'https://example.com:8443/a', 'https://example.com:443/a', 'http://example.com/path',
      'http://example.com:8080', 'http://127.0.0.1:8765/poster.png', 'http://localhost:3000', 'http://localhost:3000/a/b/?q=1#h', 'https://localhost/a',
      'http://[::1]:5173/page', 'http://app.localhost/x', 'http://localhost/%E2%9C%93%20done', 'http://localhost/bad%zz', 'http://localhost/bad%E2',
      'http://localhost/a%00b%E2%80%AEc%E2%80%A8d%20%20%20e%09f', 'http://localhost/%20%20', 'http://localhost/%C2%85%C2%A0x%C2%A0',
      'http://localhost/%EF%BB%BF', `http://localhost/${'a'.repeat(80)}`, `http://localhost/${'a'.repeat(81)}`, `http://localhost/${'%F0%9F%8E%89'.repeat(82)}`,
      'file:///etc/passwd', 'about:blank', 'data:text/html,x', '', 'nonsense', 'ftp://localhost/x', 'https://b\u00fccher.example/'].map((url) => [url]),
  },
  'popup-bounds': {
    call: (features: string, parent: number[] | null) => popupBoundsFromFeatures(
      features, parent && { x: parent[0], y: parent[1], width: parent[2], height: parent[3] }),
    inputs: ['', 'width=600,height=700', 'popup, WIDTH = 640 , Height=480px', 'width=1,height=1', 'width=99999,height=99999', 'innerWidth=900,minheight=10',
      'left=5,top=5,width=500', 'width=-5', 'width=12.9', `width=${'9'.repeat(400)}`, '\ufeffwidth\u00a0=500', 'width=500,width=900', 'width=,height=700']
      .flatMap((features) => [null, [100, 50, 1600, 900], [10, 20, 300, 200], [-1920, 0, 1921, 1081]].map((parent) => [features, parent])),
  },
  'popup-shortcut': {
    call: popupShortcutForInput,
    inputs: KEYS.flatMap((name) => [
      {}, { control: true }, { meta: true }, { control: true, alt: true }, { alt: true }, { control: true, isComposing: true }, { control: true, type: 'keyUp' },
    ].map((more) => [key(name, more)])),
  },
  'pane-window-open': {
    call: paneOpen,
    inputs: [
      ...['https://example.com/login', 'http://localhost:3000/a', 'mailto:someone@example.com', 'file:///etc/passwd', 'about:blank', '']
        .map((url) => [url, 'new-window', '']),
      ...['default', 'foreground-tab', 'background-tab', 'new-window', 'other'].flatMap((disposition) => ['', 'driving', 'no budget', 'no parent', 'parent gone']
        .map((state) => ['https://example.com/login', disposition, state])),
    ],
  },
  'popup-story': {
    call: popupStory,
    inputs: [
      ['https://accounts.google.com/o/oauth2/v2/auth?client_id=abc', [
        ['go', 'https://accounts.google.com/signin/v2'], ['title', null], ['navigate', null], ['go', 'https://accounts.google.com/signin/oauth/error/v2?a=b'],
        ['navigate in page', null], ['navigate', null], ['navigate', null], ['will navigate', 'file:///etc/passwd'], ['will navigate', 'https://example.com/'],
      ]],
      ['http://127.0.0.1:8765/poster.png', [
        ['wheel', 'in'], ['wheel', 'in'], ['wheel', 'out'], ['key', key('=', { control: true })], ['key', key('-', { meta: true })], ['key', key('0', { control: true })],
        ['key', key('a', { control: true })], ['key', key('F5')], ['key', key('r', { control: true })],
        ...Array.from({ length: 20 }, () => ['wheel', 'out'] as [string, unknown]), ['key', key('-', { control: true })],
      ]],
      ['https://example.com/', [
        ['open', 'https://idp.example.com/authorize'], ['open', 'mailto:someone@example.com'], ['child', 'https://idp.example.com/authorize'],
        ['go', 'https://accounts.google.com/signin/oauth/error'], ['navigate', null], ['wheel', 'in'], ['key', key('F5')],
      ]],
      ['https://example.com/', [['go', 'https://accounts.google.com/signin/oauth/error'], ['destroy', null], ['title', null], ['navigate', null]]],
    ],
  },
  'text-menu': { call: textMenu, inputs: [[10, 20, true], [0, 1.5, false]] },
};
