// The helpers that keep state or act on the window's stores, driven by steps or run once per input.
import { electronAPI, FakeNode, isOwnPage, settle, withClock } from './page';
import { callHook, drive } from './terminal-state';
import { useBoardStore } from '../../../../../../src/renderer/stores/board-store';
import { useConfigStore } from '../../../../../../src/renderer/stores/config-store';
import { usePopOutStore } from '../../../../../../src/renderer/stores/pop-out-store';
import * as projectCache from '../../../../../../src/renderer/stores/project-cache';
import { useProjectStore } from '../../../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../../../src/renderer/stores/session-store';
import { useToastStore } from '../../../../../../src/renderer/stores/toast-store';
import { useWorkflowStore } from '../../../../../../src/renderer/stores/workflow-store';
import { useWorkflowsPageStore } from '../../../../../../src/renderer/stores/workflows-page-store';
import * as intent from '../../../../../../src/renderer/utils/intent-keyboard-sensor';
import * as minuteClock from '../../../../../../src/renderer/utils/minute-clock';
import { onIdle } from '../../../../../../src/renderer/utils/on-idle';
import { openTaskFromNotification } from '../../../../../../src/renderer/utils/open-task-from-notification';
import { navigateFromMouse, registerPageBack } from '../../../../../../src/renderer/utils/page-back-registry';
import { KEEPS_PANE_FOCUS_ATTRIBUTE } from '../../../../../../src/renderer/utils/pane-focus';
import { popOutLinkBrowser } from '../../../../../../src/renderer/utils/pop-out-link-browser';
import { toastProjectFolderLeft } from '../../../../../../src/renderer/utils/project-folder-toast';
import { fetchProjectProbe, invalidateProjectProbeCache } from '../../../../../../src/renderer/utils/project-probe';
import { PUSH_TO_TALK_ACTION_ID } from '../../../../../../src/renderer/utils/push-to-talk-buttons';
import { isRebindCaptureActive, setRebindCaptureActive } from '../../../../../../src/renderer/utils/rebind-state';
import { resetRendererFailureReports, setRendererFailureSink } from '../../../../../../src/renderer/utils/renderer-failure';
import { runSessionToggle } from '../../../../../../src/renderer/utils/session-toggle';
import { observeResize } from '../../../../../../src/renderer/utils/shared-resize-observer';
import * as spinner from '../../../../../../src/renderer/utils/spinner-wait';
import { focusCameFromTab, installTabFocusTracker } from '../../../../../../src/renderer/utils/tab-focus';
import { toggleTaskAutomations } from '../../../../../../src/renderer/utils/task-automations';
import * as taskLinks from '../../../../../../src/renderer/utils/task-link-browser';
import { closeThisWindow, isWindowClosing } from '../../../../../../src/renderer/utils/window-closing';
import * as refusal from '../../../../../../src/renderer/utils/workflow-refusal';
import { resumeBlockMessage } from '../../../../../../src/shared/sessions/session-resume-eligibility';
import { REPORTED_FAILURE_MARKER } from '../../../../../../src/shared/error-reporting/reported-failure-marker';
import { seeded, type Random } from './random';

const random = seeded(54);
const { below, pick } = random;
const times = <Item>(count: number, make: () => Item) => Array.from({ length: count }, make);
const scripts = <Step>(count: number, length: number, make: (random: Random) => Step) => times(count, () => times(length, () => make(random)));

// ---- What the originals act on, written down ----

const log: string[] = [];
let isPopOut = false;
if (isOwnPage) Object.assign(globalThis, { location: { hash: '' } });
electronAPI.popOut = { getDescriptor: () => (isPopOut ? { kind: 'monitor', params: {} } : null), warmKind: null };
electronAPI.monitor = { revealTask: async (project: string, task: string) => { log.push(`reveal ${project} ${task}`); } };

/** Puts writing down in the place of a store's actions. The values a helper reads stay the store's own. */
function logStoreCalls(opens: string) {
  useSessionStore.setState({
    requestHideCommandBar: () => { log.push('hide command bar'); },
    setDetailTaskId: (task: string | null) => { log.push(`detail ${task}`); },
    setPendingOpenTaskId: (task: string | null) => { log.push(`pending ${task}`); },
  } as never);
  useProjectStore.setState({ openProject: async (project: string) => { log.push(`open ${project}`); return opens; } } as never);
}
const openProject = (id: string | null) => useProjectStore.setState({ currentProject: id === null ? null : { id } } as never);

function withFailures<Result>(body: () => Result): Result {
  resetRendererFailureReports();
  setRendererFailureSink((error, tags, contexts) => { log.push(`report ${tags.area} ${tags.op} ${error.name} ${JSON.stringify(contexts)}`); });
  return body();
}

/** The toasts since the last look, and what a click on each does. */
async function takeToasts() {
  const { toasts } = useToastStore.getState();
  useToastStore.setState({ toasts: [] });
  const shown = [];
  for (const { title, message, variant, reported, persistent, onOpen } of toasts) {
    const before = log.length;
    onOpen?.();
    await settle();
    shown.push({ title, message, variant, ...(reported ? { reported } : {}), persistent: persistent === true, opens: onOpen ? log.splice(before) : null });
  }
  return shown;
}

// ---- The keyboard and the focus ----

/** An element named by its place, such as `a/pill` for one inside `a`. */
class Place extends FakeNode {
  constructor(readonly name: string) { super(); }
  override contains(other?: FakeNode): boolean {
    const { name } = other as Place;
    return name === this.name || name.startsWith(`${this.name}/`);
  }
}
const places = Object.fromEntries(['a', 'a/pill', 'b', 'body'].map((name) => [name, new Place(name)]));
const placeOf = (name: string | null) => (name === null ? null : places[name]);

type IntentStep = ['connect'] | ['leave', number] | ['key', string, string, string | null] | ['focus', string | null] | ['pointer']
  | ['begin', string, string[] | null] | ['gone'] | ['end'] | ['wait', number];
function driveIntent(steps: IntentStep[]) {
  return withClock(async (clock) => {
    // Only the capturing listeners are the original's. The drag library adds its own key listener without it.
    let listeners: { type: string; run: (event: unknown) => void }[] = [];
    Object.assign(globalThis, {
      document: {
        body: places.body,
        addEventListener: (type: string, run: () => void, options: unknown) => { if (options === true || (options as { capture?: boolean })?.capture) listeners.push({ type, run }); },
        removeEventListener: (type: string, run: () => void) => { listeners = listeners.filter((known) => known.type !== type || known.run !== run); },
      },
    });
    const send = (type: string, event: object): boolean => {
      let isStopped = false;
      let isPrevented = false;
      const sent = { ...event, preventDefault: () => { isPrevented = true; }, stopImmediatePropagation: () => { isStopped = true; } };
      for (const listener of [...listeners]) if (!isStopped && listener.type === type && listeners.includes(listener)) listener.run(sent);
      if (isStopped !== isPrevented) throw new Error('a key was stopped and not prevented, or the other way round');
      return isStopped;
    };
    const { handler } = intent.IntentKeyboardSensor.activators[0];
    // The library would answer true for its own keys, so every key is one of them.
    const activation = (card: string, target: string | null, code: string): string => {
      let isPrevented = false;
      const event = { target: placeOf(target), currentTarget: placeOf(card), nativeEvent: { code }, preventDefault: () => { isPrevented = true; } };
      const isTaken = handler(event as never, { keyboardCodes: { start: [code], cancel: [], end: [] } } as never, { active: { activatorNode: { current: null } } } as never);
      if (isTaken) return 'ask library';
      return isPrevented ? 'ignore and prevent default' : 'ignore';
    };
    const log: string[] = [];
    const leaves: ((() => void) | null)[] = [];
    const node = { current: null as FakeNode | null };
    let sensor: { handleEnd(event: unknown): void } | null = null;
    const isDragging = () => (intent as unknown as { activeKeyboardDrag: unknown }).activeKeyboardDrag !== null;
    const results = await drive(steps, log, async (step) => {
      let isTaken = false;
      if (step[0] === 'connect') leaves.push(intent.IntentKeyboardSensor.setup());
      else if (step[0] === 'leave') {
        leaves[step[1]]?.();
        if (step[1] < leaves.length) leaves[step[1]] = null;
      } else if (step[0] === 'key') isTaken = send('keydown', { key: step[1], code: step[2], target: placeOf(step[3]) });
      else if (step[0] === 'focus') send('focusin', { target: placeOf(step[1]) });
      else if (step[0] === 'pointer') send('pointerdown', {});
      else if (step[0] === 'begin') {
        // A drag begins only in a drag area, and only one at a time.
        if (leaves.some(Boolean) && !isDragging()) {
          node.current = null;
          sensor = new intent.IntentKeyboardSensor({
            event: { target: null }, active: 'card', context: { current: {} }, activeNode: { node }, onStart: () => {}, onMove: () => {},
            options: step[2] ? { keyboardCodes: { start: [], cancel: step[2], end: [] } } : {},
            onEnd: () => { log.push('end'); }, onCancel: () => { log.push('cancel'); },
          } as never) as never;
          node.current = placeOf(step[1]);
        }
      } else if (step[0] === 'gone') node.current = null;
      else if (step[0] === 'end') { if (isDragging()) sensor?.handleEnd({ preventDefault: () => {} }); }
      else clock.advance(step[1]);
      return [isTaken, isDragging(), activation('a', 'a', 'Space'), activation('a', 'a', 'Enter'), activation('b', 'b', 'Space'), activation('a', 'a/pill', 'Space')];
    });
    leaves.forEach((leave) => leave?.());
    delete (globalThis as Record<string, unknown>).document;
    return results;
  });
}
const someKey = (): IntentStep => ['key', ...pick([['Tab', 'Tab'], ['ArrowDown', 'ArrowDown'], ['Enter', 'Enter'], ['Escape', 'Escape'], ['x', 'KeyX']] as [string, string][]), pick(['a', 'a/pill', 'b', 'body', null])];
const intentStep = (): IntentStep => {
  const kind = below(30);
  if (kind < 2) return ['connect'];
  if (kind === 2) return ['leave', below(3)];
  if (kind < 10) return someKey();
  if (kind < 17) return ['focus', pick(['a', 'a', 'a/pill', 'b', 'body', null])];
  if (kind === 17) return ['pointer'];
  if (kind < 23) return ['begin', pick(['a', 'b']), pick([null, ['Escape'], ['KeyX', 'Escape'], []])];
  if (kind === 23) return ['gone'];
  if (kind === 24) return ['end'];
  return ['wait', pick([0, 0, 5])];
};
const intentScripts: IntentStep[][] = [
  // Tab puts the focus on the card, and Escape ends the drag it starts.
  [['connect'], ['key', 'Tab', 'Tab', 'body'], ['focus', 'a'], ['wait', 0], ['begin', 'a', null], ['wait', 0], ['key', 'Escape', 'Escape', 'a'], ['key', 'Escape', 'Escape', 'a']],
  // A click does, and then a script.
  [['connect'], ['pointer'], ['focus', 'a'], ['key', 'Enter', 'Enter', 'a'], ['focus', 'b'], ['focus', 'a']],
  // The window comes back, which tells of the same focus again.
  [['connect'], ['key', 'Tab', 'Tab', null], ['focus', 'a'], ['wait', 0], ['focus', 'a'], ['focus', null]],
  // The dragged card leaves the page, and the body has the focus.
  [['connect'], ['begin', 'a', null], ['gone'], ['key', 'Escape', 'Escape', 'b'], ['key', 'Escape', 'Escape', 'body']],
  // The drag area leaves with a card in the air.
  [['connect'], ['connect'], ['begin', 'a', null], ['leave', 0], ['key', 'Escape', 'Escape', 'a'], ['leave', 1], ['key', 'Tab', 'Tab', null], ['focus', 'a']],
  ...scripts(200, 24, intentStep).map((steps): IntentStep[] => [['connect'], ...steps]),
];

const originStates = [false, true].flatMap((keyboardMovePending) => [null, 'a', 'b'].map((keyboardFocused) => ({ keyboardMovePending, keyboardFocused })));
const originEvents = [
  ...['Tab', 'ArrowUp', 'ArrowLeft', 'Arrow', 'arrowup', 'Enter', ' ', ''].map((key) => ({ type: 'keydown', key })),
  { type: 'pending-expired' }, { type: 'focusin', target: null }, { type: 'focusin', target: 'a' }, { type: 'pointerdown' },
];

type TabStep = ['key', string] | ['pointer'] | ['wait', number];
const windowListeners: Record<string, (event: unknown) => void> = {};
function driveTabFocus(steps: TabStep[]) {
  return withClock((clock) => {
    const { addEventListener } = globalThis;
    globalThis.addEventListener = ((type: string, run: () => void) => { windowListeners[type] = run; }) as never;
    installTabFocusTracker();
    globalThis.addEventListener = addEventListener;
    windowListeners.pointerdown({});
    return steps.map((step) => {
      if (step[0] === 'key') windowListeners.keydown({ key: step[1] });
      else if (step[0] === 'pointer') windowListeners.pointerdown({});
      else clock.advance(step[1]);
      return focusCameFromTab();
    });
  });
}

type PageBackStep = ['register', boolean] | ['leave', number] | ['back' | 'forward', [boolean, boolean] | null];
function drivePageBacks(steps: PageBackStep[]) {
  const lines: string[] = [];
  const leaves: ((() => void) | null)[] = [];
  const results = drive(steps, lines, (step) => {
    if (step[0] === 'register') {
      const index = leaves.length;
      leaves.push(registerPageBack({ goBack: () => { lines.push(`page ${index}`); return step[1]; } }));
      return null;
    }
    if (step[0] === 'leave') {
      leaves[step[1]]?.();
      if (step[1] < leaves.length) leaves[step[1]] = null;
      return null;
    }
    const can = step[1];
    const pane = can && {
      canGoBack: () => can[0], canGoForward: () => can[1],
      goBack: () => { lines.push('pane back'); }, goForward: () => { lines.push('pane forward'); },
    };
    return navigateFromMouse(pane as never, step[0]);
  });
  return results.finally(() => leaves.forEach((leave) => leave?.()));
}

// ---- Clocks and observers ----

type MinuteStep = ['subscribe', boolean] | ['leave', number] | ['wait', number];
function driveMinutes(startMs: number, steps: MinuteStep[]) {
  return withClock(async (clock) => {
    const { now } = Date;
    Date.now = () => startMs + clock.now() - 1000;
    const { subscribe, getSnapshot } = minuteClock as unknown as { subscribe(listener: () => void): () => void; getSnapshot(): number };
    const lines: string[] = [];
    const leaves: ((() => void) | null)[] = [];
    const leave = (index: number) => {
      leaves[index]?.();
      if (index < leaves.length) leaves[index] = null;
    };
    const results = await drive(steps, lines, (step) => {
      if (step[0] === 'subscribe') {
        const index = leaves.length;
        leaves.push(subscribe(() => {
          lines.push(`${index} at ${getSnapshot()}`);
          if (step[1]) leave(index);
        }));
      } else if (step[0] === 'leave') leave(step[1]);
      else clock.advance(step[1]);
      return getSnapshot();
    });
    leaves.forEach((_unused, index) => leave(index));
    Date.now = now;
    return results;
  });
}

function idle(hasIdleCallback: boolean) {
  return withClock((clock) => {
    const page = globalThis as Record<string, unknown>;
    const asked: (() => void)[] = [];
    if (hasIdleCallback) page.requestIdleCallback = (run: () => void) => { asked.push(run); };
    const lines: string[] = [];
    onIdle(() => { lines.push('ran'); });
    delete page.requestIdleCallback;
    const before = [...lines];
    clock.advance(0);
    const atOnce = [...lines];
    clock.advance(1);
    const later = [...lines];
    asked.forEach((run) => run());
    return { before, atOnce, later, whenIdle: lines };
  });
}

type SpinnerStep = ['begin' | 'end' | 'peek', number];
function driveSpinner(steps: SpinnerStep[]) {
  Object.assign((spinner as unknown as { waitState: object }).waitState, { activeCount: 0, streakStartedAtMs: null, lastEndedAtMs: 0 });
  return steps.map(([kind, nowMs]) => {
    if (kind === 'begin') return spinner.beginSpinnerWait(nowMs);
    if (kind === 'end') spinner.endSpinnerWait(nowMs);
    return spinner.spinnerWaitRemainingMs(nowMs);
  });
}
function spinnerScript(): SpinnerStep[] {
  let now = 0;
  return times(16, () => {
    now += pick([0, 0, 10, 49, 50, 51, 120, 199, 200, 500]);
    return [pick(['begin', 'begin', 'end', 'end', 'peek']), now];
  });
}

const resizeLog: string[] = [];
let resized: (entries: unknown[]) => void = () => {};
class FakeResizeObserver {
  constructor(run: (entries: unknown[]) => void) { resized = run; }
  observe(element: string): void { resizeLog.push(`observe ${element}`); }
  unobserve(element: string): void { resizeLog.push(`unobserve ${element}`); }
}
if (isOwnPage) Object.assign(globalThis, { ResizeObserver: FakeResizeObserver });
type ResizeStep = ['observe', string, boolean] | ['leave', number] | ['resized', [string, number][]];
function driveResize(steps: ResizeStep[]) {
  const leaves: ((() => void) | null)[] = [];
  const leave = (index: number) => {
    leaves[index]?.();
    if (index < leaves.length) leaves[index] = null;
  };
  const results = drive(steps, resizeLog, (step) => {
    if (step[0] === 'observe') {
      const index = leaves.length;
      leaves.push(observeResize(step[1] as never, (entry) => {
        resizeLog.push(`${index} sees ${(entry as unknown as { width: number }).width}`);
        if (step[2]) leave(index);
      }));
    } else if (step[0] === 'leave') leave(step[1]);
    else resized(step[1].map(([target, width]) => ({ target, width })));
    return null;
  });
  return results.finally(() => leaves.forEach((_unused, index) => leave(index)));
}

// ---- Tasks, projects and links ----

async function openTask(popOut: boolean, current: string | null, opens: string, project: string, task: string) {
  log.length = 0;
  isPopOut = popOut;
  openProject(current);
  logStoreCalls(opens);
  openTaskFromNotification(project, task);
  await settle();
  isPopOut = false;
  return [...log];
}

type Relayed = 'relayed' | 'no window' | 'fails';
async function relayLinks(answers: Relayed[]) {
  log.length = 0;
  let next = 0;
  electronAPI.browser = {
    navigatePopOut: async (project: string, owner: string, url: string) => {
      log.push(`relay ${project} ${owner} ${url}`);
      const answer = answers[next];
      next += 1;
      if (answer === 'fails') throw new TypeError('gone');
      return answer === 'relayed';
    },
  };
  await withFailures(async () => {
    const browser = popOutLinkBrowser('p', 't1', (url) => { log.push(`external ${url}`); });
    for (const [index] of answers.entries()) {
      browser.open(`https://x.test/${index}`);
      await settle();
    }
  });
  setRendererFailureSink(null);
  return [...log];
}

async function folderLeft(left: { path: string; reported: boolean }) {
  log.length = 0;
  electronAPI.shell = { showItemInFolder: async (path: string) => { log.push(`show ${path}`); } };
  useToastStore.setState({ toasts: [] });
  toastProjectFolderLeft(left);
  return takeToasts();
}

/** `ask` is a fetch whose answer nobody waits for. */
type ProbeStep = ['fetch', string] | ['ask', string] | ['answer', number, boolean] | ['wait', number] | ['forget'];
function driveProbes(steps: ProbeStep[]) {
  return withClock(async (clock) => {
    const { now } = Date;
    Date.now = () => clock.now();
    const lines: string[] = [];
    const asks: { resolve(probe: unknown): void; reject(error: Error): void }[] = [];
    electronAPI.projects = {
      probePath: (path: string) => {
        lines.push(`ask ${path}`);
        return new Promise((resolve, reject) => { asks.push({ resolve, reject }); });
      },
    };
    let fetches = 0;
    const results = await drive(steps, lines, async (step) => {
      if (step[0] === 'fetch') {
        const index = fetches;
        fetches += 1;
        fetchProjectProbe(step[1]).then((probe) => { lines.push(`${index} has ${probe.suggestedName}`); }, (error: Error) => { lines.push(`${index} failed: ${error.message}`); });
      } else if (step[0] === 'ask') fetchProjectProbe(step[1]).catch(() => {});
      else if (step[0] === 'answer') {
        if (step[2]) asks[step[1]]?.resolve({ suggestedName: `answer ${step[1]}` });
        else asks[step[1]]?.reject(new Error(`no answer ${step[1]}`));
      } else if (step[0] === 'wait') clock.advance(step[1]);
      else invalidateProjectProbeCache();
      await settle();
      return null;
    });
    for (const ask of asks) ask.reject(new Error('over'));
    await settle();
    invalidateProjectProbeCache();
    Date.now = now;
    return results.map((result) => result.log);
  });
}

type Outcome = { error: string } | { session: { id: string; status: string } | null };
async function toggleSession(direction: 'pause' | 'resume', projectId: string | null, prior: string | null, outcome: Outcome) {
  log.length = 0;
  useToastStore.setState({ toasts: [] });
  const answer = async (call: string) => {
    log.push(call);
    if ('error' in outcome) throw new Error(outcome.error);
    return outcome.session;
  };
  useSessionStore.setState({
    _sessionByTaskId: new Map(prior === null ? [] : [['t1', { id: prior }]]),
    suspendSession: (task: string, project: string | null) => answer(`suspend ${task} ${project}`),
    resumeSession: (task: string, prompt: string | undefined, project: string | null) => answer(`resume ${task} ${prompt ?? 'no prompt'} ${project}`),
  } as never);
  const { error } = console;
  console.error = (text: string, caught: Error) => { log.push(`${text} ${caught.message}`); };
  await runSessionToggle({ taskId: 't1', direction, projectId, onSucceeded: () => { log.push('succeeded'); } });
  console.error = error;
  return { log: [...log], toasts: await takeToasts() };
}
const ipcFailure = (text: string) => `Error invoking remote method 'session:resume': Error: ${text}`;
const failures = [
  ...(['todo', 'done', 'archived'] as const).map((reason) => ipcFailure(resumeBlockMessage(reason))),
  resumeBlockMessage('done'),
  `${ipcFailure('fatal: the host is busy')}${REPORTED_FAILURE_MARKER}`,
  ipcFailure('Is it running?'), ipcFailure('kangentic.json is broken'), ipcFailure('  '), '',
];

async function toggleAutomations(task: { id: string; title: string; automations_disabled: boolean }, projectId: string | null, current: string | null, error: string | null) {
  log.length = 0;
  useToastStore.setState({ toasts: [] });
  openProject(current);
  logStoreCalls('opened');
  const answer = async (call: string) => {
    log.push(call);
    if (error !== null) throw new Error(error);
  };
  useBoardStore.setState({ updateTask: (input: { id: string; automations_disabled: boolean }) => answer(`board ${input.id} ${input.automations_disabled}`) } as never);
  electronAPI.tasks = { update: (input: { id: string; automations_disabled: boolean }, project: string) => answer(`main ${input.id} ${input.automations_disabled} ${project}`) };
  // The board that is not open is told by marking what it looked like as out of date.
  const { dirtyProjects } = projectCache as unknown as { dirtyProjects: Set<string> };
  dirtyProjects.clear();
  const isDone = await toggleTaskAutomations(task, projectId);
  return { isDone, resynced: [...dirtyProjects], log: [...log], toasts: await takeToasts() };
}

interface Stores { popOut: boolean; browser: boolean | null; project: string | null; running: string[]; poppedOut: string[] }
type LinkStep = ['register', string] | ['leave', number] | ['open', string, string] | ['subscribe'] | ['unsubscribe', number] | ['stores', Stores] | ['wait', number];
const quietStores: Stores = { popOut: false, browser: null, project: 'p', running: ['t1'], poppedOut: [] };
function driveTaskLinks(steps: LinkStep[]) {
  return withClock(async (clock) => {
    log.length = 0;
    logStoreCalls('opened');
    let isQuiet = false;
    electronAPI.browser = { navigatePopOut: async (project: string, owner: string, url: string) => { log.push(`relay ${project} ${owner} ${url}`); return true; } };
    const setStores = ({ popOut, browser, project, running, poppedOut }: Stores) => {
      isQuiet = true;
      isPopOut = popOut;
      useConfigStore.setState({ config: { ...useConfigStore.getState().config, browser: browser === null ? undefined : { enabled: browser } } } as never);
      openProject(project);
      useSessionStore.setState({ _sessionByTaskId: new Map(['t1', 't2'].map((task) => [task, { id: task, status: running.includes(task) ? 'running' : 'suspended', projectId: `of ${task}` }])) } as never);
      usePopOutStore.setState({ openInstanceKeys: Object.fromEntries(poppedOut.map((key) => [key, true])) } as never);
      isQuiet = false;
    };
    setStores(quietStores);
    const leaves: ((() => void) | null)[] = [];
    const unsubscribes: ((() => void) | null)[] = [];
    const leave = (list: ((() => void) | null)[], index: number) => {
      list[index]?.();
      if (index < list.length) list[index] = null;
    };
    const { subscribe } = taskLinks as unknown as { subscribe(listener: () => void): () => void };
    const results = await drive(steps, log, async (step) => {
      let isOpened: boolean | null = null;
      if (step[0] === 'register') {
        const index = leaves.length;
        leaves.push(taskLinks.registerTaskLinkBrowser(step[1], { open: (url) => { log.push(`browser ${index} ${url}`); } }));
      } else if (step[0] === 'leave') leave(leaves, step[1]);
      else if (step[0] === 'open') isOpened = taskLinks.openInTaskBrowser(step[1], step[2], (url) => { log.push(`external ${url}`); });
      else if (step[0] === 'subscribe') {
        const index = unsubscribes.length;
        unsubscribes.push(subscribe(() => { if (!isQuiet) log.push(`changed ${index}`); }));
      } else if (step[0] === 'unsubscribe') leave(unsubscribes, step[1]);
      else if (step[0] === 'stores') setStores(step[1]);
      else clock.advance(step[1]);
      await settle();
      return [isOpened, ...['t1', 't2', '', null].map((task) => callHook(() => taskLinks.useTaskLinkBrowserAvailable(task)))];
    });
    for (const list of [leaves, unsubscribes]) list.forEach((release) => release?.());
    (taskLinks as unknown as { state: { pending: Map<string, unknown> } }).state.pending.clear();
    setStores(quietStores);
    return results;
  });
}
const linkStep = (): LinkStep => {
  const kind = below(20);
  if (kind < 3) return ['register', pick(['t1', 't1', 't2'])];
  if (kind < 6) return ['leave', below(4)];
  if (kind < 12) return ['open', pick(['t1', 't1', 't2']), `https://x.test/${below(1000)}`];
  if (kind === 12) return ['subscribe'];
  if (kind === 13) return ['unsubscribe', below(3)];
  if (kind < 17) return ['stores', {
    popOut: below(8) === 0, browser: pick([null, null, true, false]), project: pick(['p', 'p', 'p', null]),
    running: pick([['t1'], ['t1', 't2'], []]), poppedOut: below(3) === 0 ? ['browser:of t1:t1'] : [],
  }];
  return ['wait', pick([1, 3999, 4000])];
};

// ---- A workflow's lock ----

const workflowOf = (id: string, state: string) => ({
  id, title: `Workflow ${id}`, brief: null, source_task_id: null, state, draft: null, color_slot: 2, revision: 1, created_at: '2026-01-01T00:00:00.000Z',
  started_at: null, finished_at: null, paused_at: null, reopened_tasks: null, agent_name: null, agent_session_id: null, agent_cwd: null,
  agent_cli_target: null, agent_read_project_ids: [], plan_approval: null,
});
const summaryOf = (id: string, state: string, waitingFor: string[]) => ({
  workflow: workflowOf(id, state), taskCount: 1, doneCount: 0, inProgressCount: 0, queuedCount: 0, blockedCount: 0, neverStartedCount: 0,
  boardTasks: { t1: { displayId: 7, waitingFor, hasLinks: true, stallReason: null } }, agent: null, stalledTasks: [], hiddenBoards: [], pausedTasks: [],
});
const lanes = [{ id: 'todo', role: 'todo' }, { id: 'doing', role: null }, { id: 'review', role: null }, { id: 'done', role: 'done' }];
interface World { project: string | null; summaries: unknown[]; homeSummaries: Record<string, unknown[]>; session: { status: string; activity: string | null } | null; isStarting: boolean }
async function lock(task: Record<string, unknown>, target: string, world: World) {
  log.length = 0;
  useToastStore.setState({ toasts: [] });
  openProject(world.project);
  useWorkflowStore.setState({
    summaries: world.summaries, homeSummaries: world.homeSummaries,
    showLinks: async (id: string, home: string, workflow: string) => { log.push(`links ${id} ${home} ${workflow}`); },
  } as never);
  useWorkflowsPageStore.setState({ openWorkflow: (home: string, workflow: string, id: string | undefined) => { log.push(`workflow ${home} ${workflow} ${id}`); } } as never);
  useSessionStore.setState({
    _sessionByTaskId: new Map(world.session ? [['t1', { id: 's1', status: world.session.status }]] : []),
    sessionActivity: world.session?.activity ? { s1: world.session.activity } : {},
    spawnProgress: world.isStarting ? { t1: 'starting' } : {},
  } as never);
  const typed = task as unknown as Parameters<typeof refusal.refusedBoardMove>[0];
  const lane = lanes.find(({ id }) => id === target);
  return {
    move: refusal.refusedBoardMove(typed, target, lanes as never),
    restore: refusal.refusedRestore(typed, lane as never),
    stopped: ['todo', 'done', null].map((role) => refusal.taskStoppedNow(typed, role as never)),
    isRefused: refusal.refuseRestoreIfLocked(typed, lane as never),
    log: [...log],
    toasts: await takeToasts(),
  };
}
const lockInputs = times(300, () => [
  {
    id: 't1', display_id: 7, swimlane_id: pick(['todo', 'doing', 'doing', 'done', 'gone']),
    workflow_id: pick(['w1', 'w1', 'w1', 'w1', '', null]), workflow_project_id: pick([null, null, 'p', 'home']),
  },
  pick(['todo', 'doing', 'review', 'done', 'gone']),
  {
    project: pick(['p', 'p', 'p', null]),
    summaries: pick([[], [summaryOf('w1', 'running', [])], [summaryOf('w1', 'running', ['#4'])], [summaryOf('w1', 'paused', [])]]),
    homeSummaries: pick([{}, { home: [summaryOf('w1', 'running', ['#9'])] }]),
    session: pick([null, null, { status: 'running', activity: 'thinking' }, { status: 'running', activity: 'idle' }, { status: 'running', activity: null }, { status: 'suspended', activity: null }]),
    isStarting: below(5) === 0,
  },
]);

function closeWindow() {
  log.length = 0;
  electronAPI.window = { close: () => { log.push(`close, marked ${isWindowClosing()}`); } };
  const before = isWindowClosing();
  closeThisWindow();
  return { before, log: [...log], after: isWindowClosing() };
}

const all = {
  'keyboard-intent': { call: driveIntent, inputs: intentScripts.map((steps) => [steps]) },
  'focus-origin': {
    call: (state: never, event: never) => intent.nextFocusOrigin(state, event),
    inputs: originStates.flatMap((state) => originEvents.map((event) => [state, event])),
  },
  'tab-focus': {
    call: driveTabFocus,
    inputs: scripts(60, 14, (): TabStep => {
      const kind = below(8);
      if (kind < 5) return ['key', pick(['Tab', 'Tab', 'Tab', 'Enter', 'a'])];
      return kind === 5 ? ['pointer'] : ['wait', pick([0, 1])];
    }).map((steps) => [steps]),
  },
  'page-backs': {
    call: drivePageBacks,
    inputs: scripts(60, 16, (): PageBackStep => {
      const kind = below(8);
      if (kind < 2) return ['register', below(4) > 0];
      if (kind === 2) return ['leave', below(4)];
      return [pick(['back', 'back', 'forward']), pick([null, null, [true, true], [true, false], [false, true], [false, false]])];
    }).map((steps) => [steps]),
  },
  'minute-clock': {
    call: driveMinutes,
    inputs: [
      [59_000, [['subscribe', true], ['wait', 1000], ['subscribe', false], ['wait', 120_000], ['leave', 1], ['wait', 60_000]]],
      ...scripts(80, 12, (): MinuteStep => {
        const kind = below(8);
        if (kind < 3) return ['subscribe', below(4) === 0];
        return kind < 5 ? ['leave', below(4)] : ['wait', pick([0, 1, 999, 1000, 59_999, 60_000, 130_000])];
      }).map((steps) => [pick([0, 59_000, 1_767_225_612_345]), steps]),
    ],
  },
  'on-idle': { call: idle, inputs: [[false], [true]] },
  'spinner-waits': { call: driveSpinner, inputs: times(100, () => [spinnerScript()]) },
  'shared-resize-observer': {
    call: driveResize,
    inputs: scripts(80, 14, (): ResizeStep => {
      const kind = below(8);
      if (kind < 3) return ['observe', pick(['a', 'a', 'b']), below(4) === 0];
      if (kind < 5) return ['leave', below(5)];
      return ['resized', times(1 + below(3), () => [pick(['a', 'b', 'c']), below(100)])];
    }).map((steps) => [steps]),
  },
  'open-task-from-notification': {
    call: openTask,
    inputs: [[false, 'p', 'opened'], [false, 'q', 'opened'], [false, 'q', 'superseded'], [false, null, 'failed'], [true, 'p', 'opened'], [true, null, 'opened']].map((input) => [...input, 'p', 't1']),
  },
  'pop-out-links': {
    call: relayLinks,
    inputs: [['relayed'], ['no window'], ['fails'], ['fails', 'relayed', 'fails', 'no window']].map((answers) => [answers]),
  },
  'project-folder-left': { call: folderLeft, inputs: [[{ path: '/home/dev/x', reported: false }], [{ path: 'C:\\Users\\dev\\{x} <b/>', reported: true }]] },
  'project-probes': {
    call: driveProbes,
    inputs: [
      // An answer on its way when everything is forgotten is kept.
      [[['fetch', '/a'], ['forget'], ['fetch', '/a'], ['answer', 0, true], ['fetch', '/a'], ['answer', 1, true], ['fetch', '/a']]],
      [[['ask', '/a'], ['answer', 0, true], ['wait', 14_999], ['fetch', '/a'], ['wait', 1], ['fetch', '/a'], ['answer', 1, true]]],
      [[['ask', '/a'], ['answer', 0, false], ['fetch', '/a'], ['answer', 1, true]]],
      ...scripts(80, 14, (): ProbeStep => {
        const kind = below(12);
        if (kind < 5) return ['fetch', pick(['/a', '/a', '/b'])];
        if (kind < 9) return ['answer', below(4), below(4) > 0];
        return kind < 11 ? ['wait', pick([1, 14_999, 15_000])] : ['forget'];
      }).map((steps) => [steps]),
    ],
  },
  'session-toggle': {
    call: toggleSession,
    inputs: [
      ['pause', 'p', null, { session: null }],
      ['pause', null, 's1', { session: null }],
      ['resume', 'p', 's1', { session: { id: 's1', status: 'running' } }],
      ['resume', 'p', 's1', { session: { id: 's1', status: 'queued' } }],
      ['resume', 'p', 's1', { session: { id: 's2', status: 'running' } }],
      ['resume', null, null, { session: { id: 's1', status: 'running' } }],
      ['resume', null, 's1', { session: null }],
      ...failures.flatMap((error) => [['resume', 'p', 's1', { error }], ['pause', 'p', 's1', { error }]]),
    ],
  },
  'task-automations': {
    call: toggleAutomations,
    inputs: [false, true].flatMap((automations_disabled) => [[null, 'p1'], ['p1', 'p1'], ['p2', 'p1'], ['p2', null], [null, null]].flatMap(([project, current]) =>
      [null, ipcFailure('no such task'), `${ipcFailure('it broke')}${REPORTED_FAILURE_MARKER}`, ''].map((error) => [{ id: 't1', title: 'Fix <0/> "it"', automations_disabled }, project, current, error]))),
  },
  'task-link-browsers': {
    call: driveTaskLinks,
    inputs: [
      [[['subscribe'], ['open', 't1', 'https://x.test/1'], ['register', 't1'], ['wait', 4000], ['leave', 0], ['open', 't1', 'https://x.test/2'], ['wait', 4000]]],
      [[['open', 't1', 'https://x.test/1'], ['wait', 3999], ['open', 't1', 'https://x.test/2'], ['wait', 1], ['wait', 3999]]],
      [[['register', 't1'], ['register', 't1'], ['leave', 0], ['open', 't1', 'https://x.test/1'], ['leave', 1]]],
      ...scripts(120, 18, linkStep).map((steps) => [steps]),
    ],
  },
  'workflow-lock': { call: lock, inputs: lockInputs },
  'window-closing': { call: closeWindow, inputs: [[]] },
  'rebind-capture': {
    call: (steps: boolean[]) => [isRebindCaptureActive(), ...steps.map((isActive) => { setRebindCaptureActive(isActive); return isRebindCaptureActive(); })],
    inputs: [[[true, true, false]]],
  },
  'screen-constants': {
    call: () => ({
      keepsPaneFocus: KEEPS_PANE_FOCUS_ATTRIBUTE, spinnerWaitMs: spinner.SPINNER_WAIT_MS, spinnerStreakGapMs: spinner.SPINNER_STREAK_GAP_MS,
      pushToTalk: PUSH_TO_TALK_ACTION_ID, pendingTaskLinkMs: taskLinks.PENDING_TASK_LINK_MS,
    }),
    inputs: [[]],
  },
};

// These belong to other crates. Their inputs come from the one row of random numbers above, so they are made here
// and the recorders of those crates take them by name.
const { 'tab-focus': tabFocus, 'spinner-waits': spinnerWaits, ...own } = all;
export const tabFocusEntry = { 'tab-focus': tabFocus };
export const spinnerWaitsEntry = { 'spinner-waits': spinnerWaits };
export default own;
