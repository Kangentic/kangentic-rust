/** Push-to-talk, and the place of its chip. The microphone's script is taken as text, so `record.mjs` runs this. */
import { endings, openPage, play, replaceGlobals, type Step } from '../record/page';
import { mount, type Mounted } from '../record/hooks';
import { key, setGlobalConfig } from '../record/keys';
import { reset } from '../record/panels';
import { session } from '../record/sessions';
import { looked } from '../record/data';
import type { FakeNode } from '../../../utils/board/fixtures/record/fake-page';
import { dictationPopupActions, toPreviewCase, useDictation } from '../../../../../src/renderer/hooks/useDictation';
import { useDictationChipPosition } from '../../../../../src/renderer/hooks/useDictationChipPosition';
import { useConfigStore } from '../../../../../src/renderer/stores/config-store';
import { useDictationStore } from '../../../../../src/renderer/stores/dictation-store';
import { useSessionStore } from '../../../../../src/renderer/stores/session-store';
import { registerBrowserNavigationTarget } from '../../../../../src/renderer/utils/browser-navigation-registry';
import { noteTerminalFocus } from '../../../../../src/renderer/utils/dictation-target';
import { registerPageBack } from '../../../../../src/renderer/utils/page-back-registry';
import { setRebindCaptureActive } from '../../../../../src/renderer/utils/rebind-state';
import { registerTerminalAnchor } from '../../../../../src/renderer/utils/terminal-anchor-registry';

type Dictated = ReturnType<typeof useDictationStore.getState>;
const usual = useDictationStore.getInitialState();
const idOf = (element: unknown): string | null => (element as { node: FakeNode } | null)?.node.id ?? null;
/** The parts of the state that say something. */
function shown(state: Dictated): Record<string, unknown> {
  const { targetElement, contentEditableElement, guestAnchor, ...rest } = state;
  const parts = { ...rest, targetElement: idOf(targetElement), contentEditableElement: idOf(contentEditableElement), guestAnchor: guestAnchor && [idOf(guestAnchor.webview), guestAnchor.rect] };
  return Object.fromEntries(Object.entries(parts).filter(([, value]) => typeof value !== 'function' && value !== null && value !== false && value !== ''));
}

const FIELDS = 'textarea, input:not([type=checkbox]):not([type=radio]):not([type=button]):not([type=submit]):not([type=reset]):not([type=hidden]):not([type=file])';
const text = (id: string, fields: Partial<FakeNode> = {}): FakeNode => ({ id, tag: 'INPUT', type: 'text', value: 'say ', selection: [4, 4], parent: 'form', matches: [FIELDS], ...fields });
const guest = (id: string, answer?: unknown): FakeNode => ({ id, tag: 'WEBVIEW', answer });
const rect = { left: 10, top: 20, width: 100, height: 30 };
const page: FakeNode[] = [
  { id: 'body', tag: 'BODY' },
  { id: 'form', tag: 'FORM', parent: 'body', matches: ['form'] },
  { id: 'two', tag: 'FORM', parent: 'body', matches: ['form'] },
  text('field'), text('first', { parent: 'two' }), text('second', { parent: 'two' }),
  text('password', { type: 'password' }),
  { id: 'editor', tag: 'DIV', editable: true, parent: 'body' },
  guest('guest', { eligible: true, value: 'ab', selectionStart: 1, selectionEnd: 2, rect, richText: false }),
  guest('rich', { eligible: true, value: '', selectionStart: 0, selectionEnd: 0, rect, richText: true }),
  guest('secret', { eligible: false, reason: 'password', rect }),
  guest('button', { eligible: false, reason: 'not-text', rect }),
  guest('empty', { eligible: false, reason: 'none' }),
  guest('silent'),
];

/** A script for a guest's page is long, so only what it was called with is written down. */
const short = (entry: unknown[]) => (entry[0] === 'script' ? [...entry.slice(0, 2), String(entry[2]).split(')(').pop()] : entry);

const playDictation = (steps: Step[]) => play(steps, ({ note, send, push, noteListeners }) => {
  reset();
  useDictationStore.setState(usual, true);
  const { electronAPI } = globalThis as unknown as { electronAPI: Record<string, Record<string, (...values: unknown[]) => Promise<unknown>>> };
  const open = openPage({ nodes: page, active: 'body' });
  let written = 0;
  let worklet: { port: { onmessage: ((event: { data: unknown }) => void) | null } } | null = null;
  replaceGlobals({
    electronAPI,
    navigator: { platform: 'Win32', mediaDevices: { getUserMedia: async () => { await electronAPI.mic.open(); return { getTracks: () => [{ stop: () => note('microphone off') }] }; } } },
    AudioContext: class {
      audioWorklet = { addModule: async () => undefined };
      destination = {};
      createMediaStreamSource = () => ({ connect: () => undefined, disconnect: () => undefined });
      close = async () => undefined;
    },
    AudioWorkletNode: class {
      port = { onmessage: null };
      constructor() { worklet = this; }
      connect() { return undefined; }
      disconnect() { return undefined; }
    },
  });
  useSessionStore.setState({ sessions: ['a', 'b'].map((id) => session({ id, status: 'running' })) } as never);
  noteTerminalFocus('a');
  let before = JSON.stringify(shown(usual));
  endings.push(useDictationStore.subscribe((state) => {
    const now = shown(state);
    if (JSON.stringify(now) === before) return;
    before = JSON.stringify(now);
    note('state', now);
  }));
  const ends: (() => void)[] = [];
  endings.push(() => ends.forEach((end) => end()));
  let mounted: Mounted<undefined, void> | undefined;
  return {
    settings: (dictation: unknown, combo?: string) => setGlobalConfig({ dictation, hotkeyOverrides: combo === undefined ? {} : { 'dictation.pushToTalk': combo } }),
    loaded: () => useConfigStore.setState({ configLoaded: true }),
    'popped out': () => Object.assign(globalThis, { electronAPI: new Proxy({}, { get: (_target, name) => (name === 'popOut' ? { getDescriptor: () => ({ kind: 'stats', params: {} }) } : electronAPI[name as string]) }) }),
    mount: () => { mounted = mount(() => useDictation(), undefined); noteListeners(); },
    unmount: () => { mounted?.unmount(); noteListeners(); },
    listeners: noteListeners,
    focus: (id: string) => { open.active = open.find(id); },
    leave: (id: string) => { open.find(id).node.connected = false; },
    /** The terminal that takes the text when no field has the focus. */
    terminal: (id: string | null) => (id === null ? useSessionStore.setState({ sessions: [] } as never) : noteTerminalFocus(id)),
    send: (name: string, fields: Record<string, unknown>) => send(name, { timeStamp: performance.now(), ...fields }),
    partial: (id: string, words: string) => push('dictation.onPartial', id, words),
    final: (id: string, words: string) => push('dictation.onFinal', id, words),
    progress: (status: string) => push('dictation.onModelProgress', { modelId: 'm', status, downloadedBytes: 5, totalBytes: 10 }),
    blur: () => push('dictation.onWindowBlur'),
    guest: (event: unknown) => push('browser.onGuestMouseButton', event),
    sound: (...bytes: number[]) => worklet?.port.onmessage?.({ data: bytes }),
    act: (name: 'commit' | 'clear' | 'cancel') => dictationPopupActions[name](),
    'move to': (id: string) => dictationPopupActions.moveToInput(open.maybe(id)),
    detach: (id: string) => note('detached', dictationPopupActions.detachInput(open.maybe(id))),
    rebinding: setRebindCaptureActive,
    pane: (name: string, id: number, active: boolean) => {
      ends.push(registerBrowserNavigationTarget({ isActive: () => active, webContentsId: () => id, canGoBack: () => true, canGoForward: () => true, goBack: () => note('back', name), goForward: () => note('forward', name) }));
    },
    page: (name: string) => { ends.push(registerPageBack({ goBack: () => { note('page back', name); return true; } })); },
    look: () => {
      const entries = open.log.slice(written).map(short);
      written = open.log.length;
      if (entries.length > 0) note('page', ...entries);
    },
  };
});

const [MIC, START, OPEN, STOP, CANCEL, SUBMIT, COMMIT] = ['dictation.requestMic', 'dictation.start', 'mic.open', 'dictation.stop', 'dictation.cancel', 'dictation.submit', 'dictation.commit'];
const down: Step = ['send', 'keydown', key('F8')];
const up: Step = ['send', 'keyup', key('F8')];
const by = (settings: object = {}, combo: string | null = 'F8'): Step[] => [['settings', { enabled: true, ...settings }, ...(combo === null ? [] : [combo])], ['mount']];
const result = (id = 'd1', more: object = {}) => ({ dictationSessionId: id, engineId: 'stub', modelId: null, needsDownload: false, sentenceCaseFinal: false, ...more });
const started = (id = 'd1', more: object = {}): Step[] => [['answer', MIC, 'granted'], ['answer', START, result(id, more)]];
const records = (id = 'd1', more: object = {}): Step[] => [down, ...started(id, more), ['answer', OPEN, null]];
const at = (id: string, settings: object = {}): Step[] => [...by(settings), ['focus', id], ...records(), ['partial', 'd1', 'ONE\nTWO']];
const lets = (words: string): Step[] => [up, ['wait', 250], ['answer', STOP, words]];

const mouse = (button: number, buttons: number, more: object = {}) => ({ button, buttons, pointerType: 'mouse', ...more });
const press: Step = ['send', 'pointerdown', mouse(3, 8)];
const release: Step = ['send', 'pointerup', mouse(3, 0)];
const over = (phase: string, time: number, button = 'back', webContentsId = 7): Step => ['guest', { webContentsId, button, phase, at: time }];
const panes: Step[] = [['pane', 'other', 9, false], ['pane', 'a', 7, true]];

const dictations: Step[][] = [
  // A whole dictation into a terminal, and one more while its text is still being sent.
  [...by(), ...records(), ['sound', 1, 2], ['sound', 3], ['partial', 'd1', 'HELLO'], ['partial', 'd2', 'NOT MINE'], ['partial', 'd1', 'HELLO WORLD'], ['final', 'd2', 'x'], ['final', 'd1', 'HELLO'], up, ['sound', 4], down, ['wait', 249], ['wait', 1], ['sound', 5], down, ['partial', 'd1', 'LATE'],
    ['answer', STOP, 'Hello world.\r\n\nBye'], down, up, ['wait', 1599], ['wait', 1], down, ['terminal', 'b'], ['wait', 100], down, ['answer', MIC, 'granted'], ['wait', 1600], up, ['answer', START, result('d2')], ['answer', CANCEL, null], ['answer', SUBMIT, null], ['terminal', 'a'], ...records('d3'), ['sound', 6], ['sound', 7]],
  [...by({ autoSubmit: false, releaseBufferMs: 0 }), ...records('d1', { sentenceCaseFinal: true }), ['partial', 'd1', 'HELLO'], ['final', 'd1', 'HELLO THERE'], up, ['answer', STOP, 'HELLO AGAIN'], down],
  [...by({ releaseBufferMs: 40 }), ['terminal', null], ...records(), ['partial', 'd1', 'NOWHERE'], up, ['wait', 40], ['answer', STOP, 'Nowhere']],
  // What throws the text away.
  ...['Scratch that.', ' CLEAR THAT!? ', 'start over', 'Clear'].map((words): Step[] => [...by(), ...records(), ['partial', 'd1', 'CLEAR'], ...lets(words), ['answer', CANCEL, null], down]),
  [...by(), ...records(), ...lets('clear'), down, ['fail', CANCEL, 'gone'], down],
  [...by(), ...records(), ...lets('clear it')],
  [...by(), ...records(), ...lets('clear . that')],
  // What goes wrong.
  ...['no model', "Error invoking remote method 'dictation:stop': Error: no model", null].map((reason): Step[] => [...by(), ...records(), ['partial', 'd1', 'ONE'], up, ['wait', 250], ['fail', STOP, reason], ...records('d2')]),
  ...['denied', 'unavailable'].map((permission): Step[] => [...by(), down, ['answer', MIC, permission], up, down]),
  ...['no main', null].map((reason): Step[] => [...by(), down, ['fail', MIC, reason], down]),
  ...["Error invoking remote method 'dictation:start': Error: no model", null].map((reason): Step[] => [...by(), down, ['answer', MIC, 'granted'], ['fail', START, reason]]),
  ...['Permission dismissed', null].map((reason): Step[] => [...by(), down, ...started(), ['fail', OPEN, reason], ['fail', CANCEL, 'gone'], up]),
  [...by(), down, ['answer', MIC, 'granted'], ['answer', START, { refused: 'other-window' }], up, ['wait', 1600]],
  [...by(), down, ['answer', MIC, 'granted'], ['answer', START, { refused: 'other-window' }], ['wait', 1000], ...records(), ['wait', 600]],
  // Let go before it runs.
  [...by(), down, up, ['answer', MIC, 'granted']],
  [...by(), down, up, ['answer', MIC, 'denied']],
  [...by(), down, ['answer', MIC, 'granted'], up, ['answer', START, result()], ['answer', CANCEL, null]],
  [...by(), down, ['answer', MIC, 'granted'], up, ['answer', START, result()], ['fail', CANCEL, 'gone']],
  [...by(), down, ...started(), up, ['answer', OPEN, null], ['answer', STOP, 'Quick']],
  [...by(), down, ...started(), up, ['answer', STOP, 'Quick'], ['answer', OPEN, null]],
  // A newer one overtakes it.
  [...by(), down, up, down, ['answer', MIC, 'denied'], ['answer', MIC, 'granted'], ['answer', START, result()]],
  [...by(), down, up, down, ['fail', MIC, 'no'], ['answer', MIC, 'granted']],
  [...by(), down, ['answer', MIC, 'granted'], up, down, ['answer', START, result()], ['fail', CANCEL, 'gone'], ['answer', MIC, 'granted'], ['answer', START, result('d2')]],
  [...by(), down, ['answer', MIC, 'granted'], up, down, ['answer', START, { refused: 'other-window' }], ['answer', MIC, 'granted']],
  [...by(), down, ['answer', MIC, 'granted'], up, down, ['fail', START, 'no'], ['answer', MIC, 'granted']],
  [...by(), down, ...started(), up, ['answer', STOP, 'Quick'], ['answer', SUBMIT, null], down, ['answer', OPEN, null], ...started('d2'), ['answer', OPEN, null]],
  [...by(), down, ...started(), up, ['answer', STOP, 'Quick'], ['answer', SUBMIT, null], down, ['fail', OPEN, 'no'], ['answer', MIC, 'granted']],
  // Thrown away after the key is up: while the last words are waited for, and while they are asked for.
  ...[['act', 'cancel'], ['act', 'clear'], ['settings', { enabled: false }, 'F8']].flatMap((away): Step[][] => [
    [...at('field'), up, away as Step, ['answer', CANCEL, null], ['wait', 250]],
    [...at('field'), up, away as Step, ['wait', 250], ['answer', STOP, 'One'], ['answer', CANCEL, null]],
    [...at('field'), up, ['wait', 250], away as Step, ['answer', CANCEL, null], ['answer', STOP, 'One']],
    [...at('field'), up, ['wait', 250], away as Step, ['fail', STOP, 'gone'], ['answer', CANCEL, null]],
  ]),
  // A new press while the end of the last one is still out.
  [...by(), ...records(), ['act', 'cancel'], down, ...started('d2'), ['answer', OPEN, null], ['partial', 'd2', 'ONE'], ['answer', CANCEL, null], ['partial', 'd2', 'ONE TWO'], up, ['wait', 250]],
  [...by(), ...records(), ['act', 'cancel'], down, ['answer', CANCEL, null], ...started('d2'), ['answer', OPEN, null], ['partial', 'd2', 'ONE'], up, ['wait', 250]],
  // The keys.
  [...by(), down, ['send', 'keydown', key('F8', { repeat: true })], ['send', 'keyup', key('F9')], ['rebinding', true], up, down, ['rebinding', false], down, down, ['send', 'keydown', key('F8', { repeat: true })]],
  [...by(), ...records(), ['send', 'keydown', key('F8', { repeat: true })], down, down, ['send', 'keydown', key('F8', { repeat: true })], ['wait', 250], down],
  [...by(), ['blur'], up, ...records(), ['wait', 1234.4], ['blur'], ['blur']],
  [...by(), ['settings', { enabled: true }, 'F9'], ['listeners'], down, ['send', 'keydown', key('F9')], up, ['send', 'keyup', key('F9')], ['settings', { enabled: true }], ['listeners'], ['settings', { enabled: true }, ''], ['listeners']],
  // The modifier goes up before its key.
  [...by({}, 'Ctrl+J'), ['send', 'keydown', key('j', { code: 'KeyJ', ctrlKey: true })], ...started(), ['answer', OPEN, null], ['send', 'keyup', key('Control', { code: 'ControlLeft' })], ['send', 'keyup', key('j', { code: 'KeyJ' })], ['wait', 250]],
  // Turned off, or gone with the window.
  [['settings', {}], ['mount'], down, ['progress', 'downloading'], ['settings', { enabled: true }, 'F8'], ['listeners'], ['progress', 'downloading'], ['progress', 'done'], ['settings', { enabled: false }, 'F8'], ['listeners'], ['progress', 'downloading']],
  [...by(), ...records(), ['settings', { enabled: false }, 'F8'], ['answer', CANCEL, null]],
  [...by(), down, ['answer', MIC, 'denied'], ['settings', { enabled: false }, 'F8']],
  [...by(), down, ['settings', { enabled: false }, 'F8'], ['answer', MIC, 'granted']],
  [...by(), ['unmount'], down],
  [...by(), down, ['unmount'], ['answer', MIC, 'granted']],
  [...by(), down, ['answer', MIC, 'granted'], ['unmount'], ['answer', START, result()]],
  [...by(), down, ...started(), ['unmount'], ['answer', OPEN, null], ['answer', CANCEL, null]],
  [...by(), ...records(), ['unmount'], ['sound', 1], ['partial', 'd1', 'ONE']],
  [...by(), ...records(), up, ['unmount'], ['wait', 250]],
  [...by(), down, ['answer', MIC, 'denied'], ['unmount']],
  // Loading the models ahead.
  [['settings', { enabled: true, engineMode: 'hybrid', modelId: 'm', liveModelId: 'l', mode: 'custom', language: 'de' }, 'F8'], ['mount'], ['wait', 300], ['loaded'], ['wait', 299], ['wait', 1], ['settings', { enabled: true, language: 'fr' }, 'F8'], ['wait', 200], ['settings', { enabled: true, language: 'es' }, 'F8'], ['wait', 300],
    ['settings', { enabled: true, language: 'es', autoSubmit: false }, 'F8'], ['wait', 300], down, ['answer', MIC, 'granted'], ['settings', { enabled: false }, 'F8'], ['settings', { enabled: true }, 'F8'], ['unmount'], ['wait', 300]],
  [['settings', { enabled: true }, 'F8'], ['mount'], ['loaded'], ['wait', 300], ...[{ engineMode: 'hybrid' }, { engineMode: 'hybrid', modelId: 'm' }, { engineMode: 'hybrid', modelId: 'm', liveModelId: 'l' }, { engineMode: 'hybrid', modelId: 'm', liveModelId: 'l', mode: 'custom' }].flatMap((own): Step[] => [['settings', { enabled: true, ...own }, 'F8'], ['wait', 300]])],
  [['settings', {}], ['mount'], ['loaded']],
  [['popped out'], ['settings', { enabled: true }, 'F8'], ['loaded'], ['mount'], ['wait', 300], ['settings', { enabled: false }, 'F8']],
  // The button of a mouse: a click goes back, a hold talks.
  [...by({}, null), ...panes, press, ['send', 'mousedown', mouse(3, 8)], ['send', 'mousedown', mouse(0, 1)], ...started(), ['answer', OPEN, null], ['partial', 'd1', 'ONE'], ['wait', 199], release, ['send', 'mouseup', mouse(3, 0)], ['answer', CANCEL, null], ['wait', 10], press, release, ['answer', MIC, 'granted']],
  // The page's own click on that button is taken only while the button talks.
  [...by({}, null), ['send', 'mousedown', mouse(3, 8)], ['settings', { enabled: false }], ['send', 'mousedown', mouse(3, 8)], ['settings', { enabled: true }], ['send', 'mousedown', mouse(3, 8)], ['unmount'], ['send', 'mousedown', mouse(3, 8)]],
  [...by({}, null), ...panes, press, ...started(), ['answer', OPEN, null], ['partial', 'd1', 'ONE\nTWO'], ['wait', 199], ['partial', 'd1', 'ONE TWO'], ['wait', 1], ['partial', 'd1', 'ONE TWO THREE'], release, ['wait', 250], ['answer', STOP, 'One']],
  [...by({}, null), press, ...started(), ['wait', 200], ['partial', 'd1', 'ONE'], ['send', 'pointercancel', mouse(-1, 0, { pointerType: 'touch' })], ['send', 'pointercancel', mouse(-1, 0)]],
  [...by({}, null), press, ['wait', 200], ...started(), ['send', 'pointermove', mouse(-1, 8)], ['send', 'pointermove', mouse(0, 9)], ['send', 'pointermove', mouse(-1, 0)]],
  [...by({}, null), ['page', 'list'], press, ['send', 'pointermove', mouse(3, 1)], press, ['wait', 200], ['send', 'pointermove', mouse(3, 1)]],
  [...by({}, null), press, ['wait', 50], press, ['wait', 100], release, press, release],
  [...by({}, null), release, press, ['rebinding', true], release, ['send', 'mousedown', mouse(3, 8)], ['rebinding', false], ['blur'], ['wait', 300]],
  [...by({}, 'Mouse:Forward'), ...panes, press, ['send', 'pointerdown', mouse(4, 16)], ['send', 'pointerup', mouse(4, 0)], over('down', 5), over('down', 5, 'forward'), over('up', 100, 'forward', 9)],
  [...by({}, 'Mouse:Back+Mouse:Forward'), ...panes, press, ['send', 'pointermove', mouse(4, 24)], ['send', 'pointermove', mouse(4, 8)]],
  [...by({}, 'Mouse:Middle'), ...panes, ['send', 'pointerdown', mouse(1, 4)], ['send', 'pointerup', mouse(1, 0)], over('down', 5)],
  // The same over a Browser pane.
  [...by({}, null), ...panes, over('up', 1), over('down', 1000), over('up', 1199), ['answer', MIC, 'granted'], over('down', 2000), ['wait', 200], over('up', 2200)],
  [...by({}, null), ...panes, over('down', 1000), ...started(), ['partial', 'd1', 'ONE'], ['wait', 200], over('up', 1300, 'back', 8), over('down', 1400), ['answer', STOP, 'One']],
  [...by({}, null), over('down', 1000), over('down', 1010), over('up', 1020), over('down', 2000), over('up', 2001, 'back', 8), over('down', 3000), ['blur'], over('up', 3001)],
  [...by(), over('down', 1000)],
  // Fields. Only one alone in its form is sent.
  [...at('field'), ...lets('One.\nTwo')],
  [...at('field', { autoSubmit: false }), ...lets('One')],
  [...at('second'), ...lets('One')],
  [...at('field'), ['leave', 'field'], ['partial', 'd1', 'ONE TWO'], ...lets('One')],
  [...at('password'), ...lets('Secret')],
  [...at('editor'), ...lets('One')],
  ...['guest', 'rich', 'secret', 'button', 'empty', 'silent'].map((id): Step[] => [...at(id), ...lets('One')]),
  [...at('field'), ['act', 'clear'], ['answer', CANCEL, null]],
  // Handed from one field to another.
  [...at('field'), ['move to', 'field'], ['move to', 'first'], ['partial', 'd1', 'ONE TWO THREE'], ['detach', 'field'], ['detach', 'first'], ['partial', 'd1', 'FOUR'], ['move to', 'field'], ...lets('Five'), ['move to', 'first'], ['detach', 'first']],
  [...by(), ...records(), ['move to', 'field'], up, ['move to', 'first'], ['detach', 'field']],
  [...at('password'), ['move to', 'field']],
  [...at('guest', { autoSubmit: false }), ['move to', 'field']],
  [...at('editor'), ['move to', 'second']],
  [...by(), down, ['move to', 'field'], ['detach', 'field']],
  [...at('field'), ['detach', 'field'], ...lets('One')],
  // The chip's buttons.
  [['act', 'commit'], ['act', 'clear'], ['act', 'cancel'], ['move to', 'field'], ['detach', 'field'], ...by(), ['act', 'cancel'], ['unmount'], ['act', 'cancel'], ['detach', 'field']],
  [...by(), ...records(), ['act', 'commit']],
  [...by(), ...records(), ['final', 'd1', 'One\nTwo'], ['act', 'commit'], ['answer', COMMIT, null]],
  [...by(), ...records(), ['final', 'd1', 'One'], ['act', 'commit'], ['fail', COMMIT, 'gone']],
  [...at('field'), ['final', 'd1', 'One\nTwo'], ['act', 'commit']],
  [...at('password'), ['final', 'd1', 'One'], ['act', 'commit']],
  [...by(), ...records(), ['partial', 'd1', 'ONE'], ['act', 'cancel'], ['fail', CANCEL, 'gone'], up],
  [...by(), ...records(), ['partial', 'd1', 'ONE'], ['act', 'clear'], ['answer', CANCEL, null]],
  [...by(), down, ['answer', MIC, 'denied'], ['act', 'cancel']],
];

const box = (id: string, place: FakeNode['rect'], fields: Partial<FakeNode> = {}): FakeNode => ({ id, tag: 'DIV', parent: 'body', rect: place, ...fields });
const chipPage: FakeNode[] = [
  { id: 'body', tag: 'BODY', rect: [0, 0, 1000, 800] },
  box('chip', [0, 0, 120, 30]), box('flat', [0, 0, 0, 0]), box('wide', [0, 0, 120, 0]),
  box('pane', [100, 100, 400, 300], { attributes: { 'data-anchor-bounds': '' } }),
  box('field', [150, 200, 200, 40], { parent: 'pane' }), box('low', [150, 340, 200, 40], { parent: 'pane' }), box('free', [20, 740, 60, 40]),
  box('terminal', [500, 300, 400, 400]), box('guest', [100, 100, 600, 500], { tag: 'WEBVIEW', zoom: 2 }),
];
interface ChipStep { targetKind?: string; targetSessionId?: string; targetElement?: string; contentEditableElement?: string; guest?: string }
const playChip = (steps: Step[]) => play(steps, ({ note }) => {
  useDictationStore.setState(usual, true);
  const open = openPage({ nodes: chipPage, active: 'body', viewport: [1000, 800] });
  const chip: { current: unknown } = { current: null };
  const ends: (() => void)[] = [];
  endings.push(() => ends.forEach((end) => end()));
  let mounted: Mounted<undefined, ReturnType<typeof useDictationChipPosition>> | undefined;
  let before = 'null';
  return {
    chip: (id: string | null) => { chip.current = open.maybe(id); },
    mount: () => { mounted = mount(() => useDictationChipPosition(chip as never), undefined); },
    unmount: () => mounted?.unmount(),
    target: ({ guest: webview, targetElement, contentEditableElement, ...fields }: ChipStep) => useDictationStore.setState({
      targetKind: null, targetSessionId: null, ...fields, targetElement: open.maybe(targetElement), contentEditableElement: open.maybe(contentEditableElement), guestAnchor: webview ? { webview: open.maybe(webview), rect } : null,
    } as never),
    status: () => useDictationStore.setState({ partialText: 'one' }),
    terminal: (id: string, element: string) => { ends.push(registerTerminalAnchor(id, open.maybe(element))); },
    size: (id: string, place: [number, number, number, number]) => { open.find(id).node.rect = place; },
    leave: (id: string) => { open.find(id).node.connected = false; },
    look: () => {
      const now = mounted?.result() ?? null;
      if (JSON.stringify(now) === before) return;
      before = JSON.stringify(now);
      note('chip', now);
    },
  };
});
const chips: Step[][] = [
  [['chip', 'chip'], ['target', { targetKind: 'input', targetElement: 'field' }], ['mount'], ['size', 'field', [150, 220, 200, 40]], ['wait', 15], ['wait', 1], ['size', 'chip', [0, 0, 300, 30]], ['wait', 16], ['size', 'chip', [0, 0, 300, 0]], ['size', 'field', [150, 100, 200, 40]], ['wait', 16], ['size', 'chip', [0, 0, 300, 30]], ['wait', 16],
    ['leave', 'field'], ['wait', 16], ['unmount']],
  [['chip', 'chip'], ['mount'], ['target', { targetKind: 'input', targetElement: 'low' }], ['target', { targetKind: 'input', contentEditableElement: 'free' }], ['target', { targetKind: 'input', targetElement: 'low', contentEditableElement: 'free' }], ['target', { targetKind: 'input' }], ['target', { targetElement: 'low' }]],
  // The terminal can come after the chip.
  [['chip', 'chip'], ['target', { targetKind: 'terminal', targetSessionId: 'a' }], ['mount'], ['terminal', 'a', 'terminal'], ['wait', 16], ['target', { targetKind: 'terminal', targetSessionId: 'b' }], ['target', { targetKind: 'terminal' }], ['target', { targetKind: 'terminal', targetSessionId: '' }]],
  [['chip', 'chip'], ['target', { targetKind: 'input', targetElement: 'field', guest: 'guest' }], ['mount'], ['target', { guest: 'guest' }], ['leave', 'guest'], ['wait', 16], ['target', { targetKind: 'input', targetElement: 'field' }]],
  // Without the chip there is no place, and one that is not laid out yet keeps the last.
  [['target', { targetKind: 'input', targetElement: 'field' }], ['mount'], ['chip', 'flat'], ['wait', 16], ['chip', 'wide'], ['wait', 16], ['chip', 'chip'], ['wait', 16], ['chip', 'flat'], ['size', 'field', [150, 100, 200, 40]], ['wait', 16], ['status'], ['chip', null], ['wait', 16]],
  [['chip', 'chip'], ['target', { targetKind: 'input', targetElement: 'field' }], ['mount'], ['unmount'], ['size', 'field', [150, 100, 200, 40]], ['wait', 32]],
];

const words = ['HELLO WORLD', 'Hello', 'HELLO.', '12 ONE', '...', '12', '', ' \u00c9COLE \u00c0 PARIS', '\u4f60\u597d ABC', '\u0130STANBUL', 'STRASSE \u1e9e', '\u01c5 A', '\u01c4 A', 'A\u3001B', "I'M", '\ufb01', '\u03a3\u039f\u03a6\u039f\u03a3', '\u02b0 A'];
const scenes = (all: Step[][]) => all.map((steps) => [looked(steps)]) as [Step[]][];
export default {
  dictation: { call: playDictation, inputs: scenes(dictations) },
  'dictation-chip': { call: playChip, inputs: scenes(chips) },
  'preview-case': { call: toPreviewCase, inputs: words.map((word) => [word] as [string]) },
};
