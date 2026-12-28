/** Shortcuts, the buttons of a mouse, the pages over the board, the menu of files and the links of a task. */
import { play, type Scene, type Step } from './page';
import { mount, type Mounted } from './hooks';
import { useEffectiveCombo, useFormattedCombo, useKeybinding } from '../../../../../src/renderer/hooks/useKeybinding';
import { closeCrossProjectPages, isAppPageShowing, isCrossProjectPageShowing, useAppPageShowing, useCrossProjectPageShowing } from '../../../../../src/renderer/hooks/useCrossProjectPage';
import { useBrowserMouseNavigation } from '../../../../../src/renderer/hooks/useBrowserMouseNavigation';
import { useDescriptionMentions } from '../../../../../src/renderer/hooks/useDescriptionMentions';
import { useLinkOpener } from '../../../../../src/renderer/hooks/useLinkOpener';
import { useAnnouncementsStore } from '../../../../../src/renderer/stores/announcements-store';
import { useConfigStore } from '../../../../../src/renderer/stores/config-store';
import { useKnowledgeGraphStore } from '../../../../../src/renderer/stores/knowledge-graph-store';
import { useMonitorStore } from '../../../../../src/renderer/stores/monitor-store';
import { usePopOutStore } from '../../../../../src/renderer/stores/pop-out-store';
import { useUpdaterStore } from '../../../../../src/renderer/stores/updater-store';
import { useUsageDashboardStore } from '../../../../../src/renderer/stores/usage-dashboard-store';
import { useWorkflowsPageStore } from '../../../../../src/renderer/stores/workflows-page-store';
import { registerBrowserNavigationTarget } from '../../../../../src/renderer/utils/browser-navigation-registry';
import { registerPageBack } from '../../../../../src/renderer/utils/page-back-registry';
import { setRebindCaptureActive } from '../../../../../src/renderer/utils/rebind-state';
import { registerTaskLinkBrowser } from '../../../../../src/renderer/utils/task-link-browser';

const usualConfig = useConfigStore.getState();
/** Puts back the settings, with some of the person's own over them. */
export function setGlobalConfig(own: Record<string, unknown>): void {
  useConfigStore.setState({ globalConfig: { ...usualConfig.globalConfig, ...own }, config: { ...usualConfig.config, ...own } } as never);
}

const noModifiers = { ctrlKey: false, metaKey: false, altKey: false, shiftKey: false };
/** The fields of a key press. */
export const key = (name: string, more: Record<string, unknown> = {}) => ({ key: name, code: name, ...noModifiers, repeat: false, ...more });
const pointer = (button: number, buttons: number) => ({ button, buttons, pointerType: 'mouse' });

type Options = { enabled?: boolean; capture?: boolean; target?: 'window' | 'document'; preventDefault?: boolean; stopPropagation?: boolean; chordedPress?: boolean; asks?: boolean };

const playShortcut = (steps: Step[]) => play(steps, ({ note, send, noteListeners }) => {
  setGlobalConfig({});
  setRebindCaptureActive(false);
  let isWanted = true;
  let mounted: Mounted<{ action: string; name: string; options: Options }, void> | undefined;
  const bind = ({ action, name, options: { asks, ...options } }: { action: string; name: string; options: Options }): void => useKeybinding(
    action,
    (event) => note('runs', name, event.type),
    asks ? { ...options, when: (event) => { note('asks', name, event.type); return isWanted; } } : options,
  );
  return {
    mount: (action: string, name: string, options: Options) => { mounted = mount(bind, { action, name, options }); noteListeners(); },
    draw: (action: string, name: string, options: Options) => { mounted?.update({ action, name, options }); noteListeners(); },
    /** Another component with a shortcut of its own, which stays. */
    'mount too': (action: string, name: string, options: Options) => { mount(bind, { action, name, options }); noteListeners(); },
    unmount: () => { mounted?.unmount(); noteListeners(); },
    listeners: noteListeners,
    keys: (own: Record<string, string>) => setGlobalConfig({ hotkeyOverrides: own }),
    rebinding: setRebindCaptureActive,
    wants: (now: boolean) => { isWanted = now; },
    send,
  };
});

const f5 = key('F5');
const modR = key('r', { code: 'KeyR', ctrlKey: true });
const shortcuts: { steps: Step[] }[] = [
  { steps: [['mount', 'browser.reload', 'a', {}], ['send', 'keydown', f5], ['send', 'keydown', modR], ['send', 'keydown', { ...f5, ctrlKey: true }], ['send', 'keydown', { ...f5, repeat: true }], ['unmount'], ['send', 'keydown', f5]] },
  // The newest handler runs, with the listeners it had.
  { steps: [['mount', 'browser.reload', 'a', {}], ['draw', 'browser.reload', 'b', {}], ['send', 'keydown', f5]] },
  { steps: [['mount', 'browser.reload', 'a', { capture: true, target: 'document', preventDefault: false }], ['send', 'keydown', f5], ['draw', 'browser.reload', 'a', { stopPropagation: false }], ['send', 'keydown', f5], ['draw', 'browser.reload', 'a', { enabled: false }], ['send', 'keydown', f5], ['draw', 'browser.reload', 'a', { enabled: true }], ['send', 'keydown', f5]] },
  // `when` is asked for every key, before the key is compared.
  { steps: [['mount', 'browser.reload', 'a', { asks: true }], ['send', 'keydown', key('x')], ['send', 'keydown', f5], ['wants', false], ['send', 'keydown', f5], ['draw', 'browser.reload', 'b', {}], ['send', 'keydown', f5]] },
  { steps: [['mount', 'commandBar.toggle', 'a', {}], ['send', 'keydown', key('P', { code: 'KeyP', ctrlKey: true, shiftKey: true })], ['rebinding', true], ['send', 'keydown', key('P', { code: 'KeyP', ctrlKey: true, shiftKey: true })], ['rebinding', false],
    ['keys', { 'commandBar.toggle': 'Alt+J' }], ['listeners'], ['send', 'keydown', key('P', { code: 'KeyP', ctrlKey: true, shiftKey: true })], ['send', 'keydown', key('j', { code: 'KeyJ', altKey: true })],
    ['keys', { 'commandBar.toggle': 'Mouse:Middle' }], ['listeners'], ['send', 'pointerdown', pointer(1, 4)], ['send', 'pointerdown', pointer(0, 1)], ['send', 'keydown', key('j', { code: 'KeyJ', altKey: true })],
    // An empty one counts as none of their own.
    ['keys', { 'commandBar.toggle': '' }], ['send', 'keydown', key('P', { code: 'KeyP', ctrlKey: true, shiftKey: true })]] },
  // Without keys nothing listens, until the person sets some. Fixed keys stay as they are.
  { steps: [['mount', 'session.cyclePrev', 'a', {}], ['keys', { 'session.cyclePrev': 'F9' }], ['listeners'], ['send', 'keydown', key('F9')]] },
  { steps: [['mount', 'browser.reload', 'a', {}], ['keys', { 'browser.reload': 'F9' }], ['send', 'keydown', key('F9')], ['send', 'keydown', f5]] },
  // An action with a second key keeps it beside a mouse button of the person's own.
  { steps: [['mount', 'changes.nextChange', 'a', {}], ['send', 'keydown', key('F7')], ['keys', { 'changes.nextChange': 'Mouse:Middle' }], ['listeners'], ['send', 'pointerdown', pointer(1, 4)], ['send', 'keydown', key('F7')]] },
  // Two at once.
  { steps: [['mount', 'browser.reload', 'a', {}], ['mount too', 'commandBar.toggle', 'b', {}], ['mount too', 'browser.reload', 'c', { target: 'document', stopPropagation: false }], ['send', 'keydown', f5], ['send', 'keydown', key('P', { code: 'KeyP', ctrlKey: true, shiftKey: true })],
    ['keys', { 'browser.reload': 'F9', 'commandBar.toggle': 'F9' }], ['send', 'keydown', key('F9')], ['unmount'], ['send', 'keydown', f5], ['send', 'keydown', key('F9')]] },
  { steps: [['mount', 'not.known', 'a', {}], ['send', 'keydown', f5]] },
  // A second button while the first is down comes as a move.
  { steps: [['mount', 'dictation.pushToTalk', 'a', {}], ['send', 'pointerdown', pointer(3, 8)], ['send', 'pointermove', pointer(3, 9)], ['send', 'pointerdown', pointer(3, 9)]] },
  { steps: [['mount', 'dictation.pushToTalk', 'a', { chordedPress: true, asks: true }], ['send', 'pointermove', pointer(3, 9)], ['send', 'pointermove', pointer(-1, 9)], ['send', 'pointermove', pointer(3, 1)], ['wants', false], ['send', 'pointermove', pointer(3, 9)], ['send', 'pointerdown', pointer(3, 8)]] },
  { steps: [['mount', 'browser.reload', 'a', { chordedPress: true }]] },
  { steps: [['mount', 'commandBar.toggle', 'a', { chordedPress: true }], ['keys', { 'commandBar.toggle': 'Mouse:Back+Mouse:Forward' }], ['listeners'], ['send', 'pointerdown', pointer(3, 8)], ['send', 'pointermove', pointer(4, 24)]] },
];

function combos(action: string | null, own: Record<string, string>): unknown {
  setGlobalConfig({ hotkeyOverrides: own });
  const effective = mount(() => useEffectiveCombo(action ?? undefined), undefined).result();
  return [effective, action === null ? null : mount(() => useFormattedCombo(action), undefined).result()];
}

const pageStores = {
  stats: () => useUsageDashboardStore.setState({ statsOpen: true }),
  monitor: () => useMonitorStore.setState({ monitorOpen: true }),
  'knowledge-graph': () => useKnowledgeGraphStore.setState({ graphOpen: true }),
  workflows: () => useWorkflowsPageStore.setState({ pageOpen: true }),
  announcements: () => useAnnouncementsStore.setState({ pageOpen: true }),
  updates: () => useUpdaterStore.setState({ pageOpen: true }),
};
type PageName = keyof typeof pageStores;

function appPages(open: PageName[], poppedOut: string[]): unknown {
  const closed: string[] = [];
  const closes = (name: string) => () => { closed.push(name); };
  useUsageDashboardStore.setState({ statsOpen: false, close: closes('stats') });
  useMonitorStore.setState({ monitorOpen: false, close: closes('monitor') });
  useKnowledgeGraphStore.setState({ graphOpen: false, close: closes('knowledge-graph') });
  useWorkflowsPageStore.setState({ pageOpen: false, close: closes('workflows') });
  useAnnouncementsStore.setState({ pageOpen: false });
  useUpdaterStore.setState({ pageOpen: false });
  usePopOutStore.setState({ openInstanceKeys: Object.fromEntries(poppedOut.map((name) => [name, true])) });
  for (const name of open) pageStores[name]();
  closeCrossProjectPages();
  const shown = [isCrossProjectPageShowing(), isAppPageShowing()];
  const drawn = [mount(useCrossProjectPageShowing, undefined).result(), mount(useAppPageShowing, undefined).result()];
  if (String(shown) !== String(drawn)) throw new Error('the two reads disagree');
  return { crossProject: shown[0], app: shown[1], closed };
}

const playMouse = (steps: Step[]) => play(steps, ({ note, send, push, noteListeners }) => {
  setGlobalConfig({});
  setRebindCaptureActive(false);
  const ends: (() => void)[] = [];
  const mounted = mount(useBrowserMouseNavigation, undefined);
  noteListeners();
  return {
    pane: (name: string, pane: { active: boolean; id: number | null; back: boolean; forward: boolean }) => {
      ends.push(registerBrowserNavigationTarget({
        isActive: () => pane.active,
        webContentsId: () => pane.id,
        canGoBack: () => pane.back,
        canGoForward: () => pane.forward,
        goBack: () => note('back', name),
        goForward: () => note('forward', name),
      }));
    },
    page: (name: string, goes: boolean) => { ends.push(registerPageBack({ goBack: () => { note('page back', name); return goes; } })); },
    talk: (dictation: unknown, own: Record<string, string>) => setGlobalConfig({ dictation, hotkeyOverrides: own }),
    rebinding: setRebindCaptureActive,
    send,
    guest: (event: unknown) => push('browser.onGuestMouseButton', event),
    end: () => { mounted.unmount(); ends.forEach((end) => end()); noteListeners(); },
  };
});
const pane = { active: true, id: 7, back: true, forward: true };
const [backPress, forwardPress] = [pointer(3, 8), pointer(4, 16)];
const guest = (button: string, more: Record<string, unknown> = {}) => ({ webContentsId: 7, button, phase: 'up', at: 1, ...more });
const mouse: { steps: Step[] }[] = [
  { steps: [['send', 'pointerdown', backPress], ['pane', 'a', pane], ['send', 'pointerdown', backPress], ['send', 'pointerdown', forwardPress], ['send', 'pointerdown', pointer(1, 4)], ['send', 'pointerdown', pointer(0, 1)], ['rebinding', true], ['send', 'pointerdown', backPress], ['rebinding', false], ['end'], ['send', 'pointerdown', backPress]] },
  { steps: [['page', 'list', true], ['send', 'pointerdown', backPress], ['send', 'pointerdown', forwardPress], ['pane', 'a', { ...pane, back: false, forward: false }], ['send', 'pointerdown', backPress], ['page', 'top', false], ['send', 'pointerdown', backPress], ['end']] },
  { steps: [['pane', 'a', { ...pane, active: false }], ['send', 'pointerdown', backPress], ['guest', guest('back')], ['guest', guest('back', { phase: 'down' })], ['guest', guest('forward')], ['guest', guest('back', { webContentsId: 9 })], ['pane', 'new', { ...pane, id: null }], ['guest', guest('back', { webContentsId: 9 })], ['end'], ['guest', guest('back')]] },
  // The button held to talk moves nothing.
  { steps: [['pane', 'a', pane], ['talk', { enabled: true }, {}], ['send', 'pointerdown', backPress], ['send', 'pointerdown', forwardPress], ['guest', guest('back')], ['guest', guest('forward')], ['talk', { enabled: false }, {}], ['send', 'pointerdown', backPress],
    ['talk', { enabled: true }, { 'dictation.pushToTalk': 'Mouse:Forward' }], ['send', 'pointerdown', backPress], ['send', 'pointerdown', forwardPress], ['talk', { enabled: true }, { 'dictation.pushToTalk': 'F8' }], ['send', 'pointerdown', forwardPress], ['talk', {}, {}], ['guest', guest('back')], ['end']] },
];

type Field = { value: string; mentionSearchCwd?: string | null; disabled?: boolean };
const playMentions = (steps: Step[]) => play(steps, ({ note, send, noteListeners }: Scene) => {
  let field: Field = { value: '' };
  const textarea = { focus: () => note('focus'), setSelectionRange: (start: number, end: number) => note('cursor', start, end) };
  const textareaRef: { current: typeof textarea | null } = { current: textarea };
  const draw = (props: Field) => useDescriptionMentions({
    ...props,
    onChange: (text: string) => { note('change', text); field = { ...field, value: text }; mounted?.update(field); },
    textareaRef: textareaRef as never,
  });
  let mounted: Mounted<Field, ReturnType<typeof draw>> | undefined;
  const menu = () => (mounted as Mounted<Field, ReturnType<typeof draw>>).result();
  const event = (name: string) => ({ key: name, preventDefault: () => note('prevented'), stopPropagation: () => note('stopped') });
  return {
    mount: (props: Field) => { field = props; mounted = mount(draw, props); },
    draw: (props: Partial<Field>) => { field = { ...field, ...props }; mounted?.update(field); },
    /** What the field does when the person types: its text changes, and its cursor stands behind what was typed. */
    type: (value: string, start = value.length, end = start) => {
      field = { ...field, value };
      menu().handleTextareaChangeCapture({ currentTarget: { value, selectionStart: start, selectionEnd: end } } as never);
      mounted?.update(field);
    },
    select: (start: number, end = start) => menu().handleTextareaSelect({ currentTarget: { value: field.value, selectionStart: start, selectionEnd: end } } as never),
    blur: () => menu().handleTextareaBlur(),
    key: (name: string) => menu().handleTextareaKeyDown(event(name) as never),
    press: (name: string) => send('keydown', key(name)),
    active: (index: number) => menu().setActiveIndex(index),
    pick: (index: number) => menu().selectItem(menu().items[index]),
    reset: () => menu().reset(),
    gone: () => { textareaRef.current = null; },
    unmount: () => { mounted?.unmount(); noteListeners(); },
    menu: () => {
      const { menuOpen, items, isLoading, helperText, activeIndex } = menu();
      note(menuOpen, items.map((item) => item.path), isLoading, helperText, activeIndex);
      noteListeners();
    },
  };
});
const search = 'projects.searchEntries';
const found = (...paths: string[]) => ({ entries: paths.map((path) => ({ path, kind: 'file', parentPath: null })), truncated: false });
const open: Step[] = [['mount', { value: '', mentionSearchCwd: '/work' }], ['type', 'see @src'], ['wait', 120], ['answer', search, found('src/a.ts', 'src/b.ts', 'src/c.ts')]];
const mentions: { steps: Step[] }[] = [
  { steps: [['mount', { value: '', mentionSearchCwd: '/work' }], ['menu'], ['type', 'see @'], ['menu'], ['type', 'see @s'], ['menu'], ['wait', 119], ['type', 'see @sr'], ['wait', 119], ['wait', 1], ['answer', search, found('src/a.ts', 'src/b.ts')], ['menu'],
    // The entries of the last search stay while the next one runs.
    ['active', 1], ['type', 'see @src'], ['menu'], ['wait', 120], ['answer', search, found()], ['menu'], ['type', 'see @src '], ['menu'], ['unmount']] },
  // An answer that comes too late counts for nothing.
  { steps: [['mount', { value: '', mentionSearchCwd: '/work' }], ['type', '@a'], ['wait', 120], ['type', '@ab'], ['wait', 120], ['answer', search, found('late')], ['menu'], ['answer', search, found('ab')], ['menu'], ['type', '@abc'], ['wait', 120], ['fail', search, 'no'], ['menu'], ['type', '@abcd'], ['menu']] },
  { steps: [...open, ['key', 'ArrowDown'], ['menu'], ['key', 'ArrowUp'], ['key', 'ArrowUp'], ['menu'], ['key', 'ArrowDown'], ['menu'], ['key', 'x'], ['key', 'ArrowDown'], ['key', 'Enter'], ['menu'], ['wait', 16], ['key', 'Enter'], ['key', 'ArrowDown']] },
  { steps: [...open, ['key', 'Tab'], ['gone'], ['wait', 16]] },
  // A mention in the middle of the text takes the space behind it, and one with nothing found takes its keys all the same.
  { steps: [...open, ['type', 'see @src and more', 8], ['pick', 2], ['wait', 16], ['menu']] },
  { steps: [['mount', { value: '', mentionSearchCwd: '/work' }], ['type', '@x'], ['key', 'ArrowDown'], ['key', 'ArrowUp'], ['key', 'Enter'], ['key', 'Tab'], ['menu']] },
  // Escape closes the menu of this mention, until the mention is another one.
  { steps: [...open, ['press', 'a'], ['press', 'Escape'], ['menu'], ['select', 8], ['menu'], ['press', 'Escape'], ['type', 'see @srcs'], ['menu'], ['press', 'Escape'], ['type', 'see @src'], ['menu'], ['press', 'Escape'], ['select', 2], ['select', 8], ['menu']] },
  // It stays closed while the field is off.
  { steps: [...open, ['press', 'Escape'], ['draw', { mentionSearchCwd: null }], ['select', 8], ['menu'], ['draw', { mentionSearchCwd: '/work' }], ['select', 8], ['menu']] },
  // Places in the text are counted as the page counts them.
  { steps: [['mount', { value: '', mentionSearchCwd: '/work' }], ['type', '\u00e9\u{1F600} @src and \u4f60', 8], ['wait', 120], ['answer', search, found('src/\u00e9.ts')], ['menu'], ['pick', 0], ['wait', 16], ['menu']] },
  { steps: [...open, ['blur'], ['menu'], ['select', 8], ['menu'], ['select', 4, 8], ['menu'], ['select', 8], ['reset'], ['menu']] },
  { steps: [...open, ['draw', { disabled: true }], ['menu'], ['type', 'see @srcx'], ['menu'], ['draw', { disabled: false }], ['menu'], ['type', 'see @src'], ['menu']] },
  { steps: [...open, ['draw', { mentionSearchCwd: '/other' }], ['menu'], ['wait', 120], ['answer', search, found('o')], ['menu'], ['draw', { mentionSearchCwd: null }], ['menu'], ['type', 'see @srcx'], ['menu']] },
  { steps: [['mount', { value: '', mentionSearchCwd: '' }], ['type', '@a'], ['menu'], ['wait', 120]] },
  { steps: [['mount', { value: '@a', mentionSearchCwd: '/work', disabled: true }], ['type', '@a'], ['menu'], ['wait', 120]] },
  { steps: [['mount', { value: '', mentionSearchCwd: '/work' }], ['type', '@a'], ['unmount'], ['wait', 120]] },
  { steps: [['mount', { value: '', mentionSearchCwd: '/work' }], ['type', '@a'], ['wait', 120], ['unmount'], ['answer', search, found('a')]] },
];

const click = (more: Record<string, boolean> = {}) => ({ ...noModifiers, ...more });
const playLinks = (steps: Step[]) => play(steps, ({ note }) => {
  setGlobalConfig({});
  const ends = new Map<string, () => void>();
  let mounted: Mounted<string | null, ReturnType<typeof useLinkOpener>> | undefined;
  return {
    mount: (taskId: string | null) => { mounted = mount(useLinkOpener, taskId); },
    draw: (taskId: string | null) => mounted?.update(taskId),
    setting: (linkClickTarget: string) => setGlobalConfig({ linkClickTarget }),
    pane: (taskId: string) => { ends.set(taskId, registerTaskLinkBrowser(taskId, { open: (url) => note('pane', taskId, url) })); },
    'pane gone': (taskId: string) => ends.get(taskId)?.(),
    rows: () => note(mounted?.result().rows),
    open: (url: string, modifiers: Record<string, boolean>) => mounted?.result().open(url, modifiers as never),
  };
});
const links: { steps: Step[] }[] = [
  { steps: [['mount', 'task'], ['rows'], ['open', 'a', click()], ['pane', 'task'], ['rows'], ['open', 'a', click()], ['open', 'a', click({ ctrlKey: true })], ['open', 'a', click({ metaKey: true })], ['open', 'a', click({ shiftKey: true })],
    ['setting', 'kangentic'], ['rows'], ['open', 'a', click()], ['open', 'a', click({ ctrlKey: true })], ['open', 'a', click({ altKey: true })], ['draw', 'other'], ['rows'], ['open', 'a', click()], ['draw', 'task'], ['open', 'a', click()], ['pane gone', 'task'], ['rows'], ['open', 'a', click()], ['open', 'a', click({ ctrlKey: true })]] },
  { steps: [['setting', 'kangentic'], ['mount', null], ['rows'], ['open', 'a', click()]] },
  { steps: [['setting', 'kangentic'], ['pane', 'task'], ['mount', ''], ['rows'], ['open', 'a', click()]] },
  { steps: [['setting', 'later'], ['pane', 'task'], ['mount', 'task'], ['rows'], ['open', 'a', click()], ['pane gone', 'task']] },
];

const actions = ['commandBar.toggle', 'browser.reload', 'dictation.pushToTalk', 'session.cyclePrev', 'project.cycleNext', 'not.known', null];
const scenes = (all: { steps: Step[] }[]) => all.map(({ steps }) => [steps]);
export default {
  shortcuts: { call: playShortcut, inputs: scenes(shortcuts) },
  combos: {
    call: combos,
    inputs: [...actions.map((action) => [action, {}]), ...['Mod+K', 'Mouse:Back+Mouse:Forward', ''].map((combo) => ['commandBar.toggle', { 'commandBar.toggle': combo }]), ['browser.reload', { 'browser.reload': 'F9' }]] as [string | null, Record<string, string>][],
  },
  'app-pages': {
    call: appPages,
    inputs: [
      [[], []],
      ...(Object.keys(pageStores) as PageName[]).flatMap((name) => [[[name], []], [[name], [name]], [[], [name]]]),
      [['stats', 'monitor'], ['stats']], [['stats', 'monitor'], ['stats', 'monitor']], [Object.keys(pageStores), ['workflows']],
    ] as [PageName[], string[]][],
  },
  'mouse-navigation': { call: playMouse, inputs: scenes(mouse) },
  mentions: { call: playMentions, inputs: scenes(mentions) },
  links: { call: playLinks, inputs: scenes(links) },
};
