/** The originals that report, start or play something for the window. */
import { DEFAULT_CONFIG, type ActivityState, type NotificationEventKey, type NotificationSound } from '../../../../../../src/shared/types';
import { useBoardStore } from '../../../../../../src/renderer/stores/board-store';
import { useConfigStore } from '../../../../../../src/renderer/stores/config-store';
import { usePopOutStore } from '../../../../../../src/renderer/stores/pop-out-store';
import { usePrSignInStore } from '../../../../../../src/renderer/stores/pr-sign-in-store';
import { useProjectStore } from '../../../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../../../src/renderer/stores/session-store';
import { useToastStore } from '../../../../../../src/renderer/stores/toast-store';
import { useUsageDashboardStore } from '../../../../../../src/renderer/stores/usage-dashboard-store';
import { afterSignInSaved } from '../../../../../../src/renderer/utils/after-sign-in-saved';
import * as prompts from '../../../../../../src/renderer/utils/board-prompt-start';
import * as restart from '../../../../../../src/renderer/utils/dev-restart';
import * as sounds from '../../../../../../src/renderer/utils/event-sound-player';
import * as failures from '../../../../../../src/renderer/utils/renderer-failure';
import { each, seeded } from './helpers';
import { withMain } from './page';
import { session, task } from './samples';

type Step = [string, ...unknown[]];
const next = seeded(67);
const pick = <Value>(values: readonly Value[]): Value => values[next(values.length)];
const settled = async () => { for (let turn = 0; turn < 20; turn += 1) await Promise.resolve(); };
interface Request { land: (value: never) => void; fail: (error: unknown) => void }
const ask = (requests: Request[]) => new Promise<never>((land, fail) => { requests.push({ land: land as never, fail }); });
/** Names the recorder adds, since the originals do not export them. */
const hidden = <Hidden>(module: unknown) => module as Hidden;

// ---- Reports ----

interface Thrown { name: string | null; message: string; stack?: string; code?: string }
function thrown({ name, message, ...more }: Thrown): unknown {
  if (name === null) return message;
  return Object.assign(new (name === 'TypeError' ? TypeError : Error)(message), { name, ...more });
}
/** Collects what is reported while `body` runs. */
async function reporting<Result>(body: () => Result | Promise<Result>): Promise<{ result: Result; reports: unknown[][] }> {
  const reports: unknown[][] = [];
  failures.resetRendererFailureReports();
  failures.setRendererFailureSink((error, tags, contexts, fingerprint) => void reports.push([{ name: error.name, message: error.message, stack: error.stack }, tags, contexts, fingerprint]));
  try {
    return { result: await body(), reports };
  } finally {
    failures.setRendererFailureSink(null);
  }
}
const STACK = 'Error: secret words\n    at open (app://kangentic/index.js:10:5)\n    at C:\\Users\\dev\\notes\\index.js:1:2';
const thrownErrors: Thrown[] = [
  { name: 'Error', message: 'secret words' }, { name: 'TypeError', message: "Cannot read properties of null (reading 'x')" }, { name: 'AbortError', message: 'stop' },
  { name: 'RefusalError', message: 'no' }, { name: 'UserConfigurationError', message: 'no' }, { name: 'Error', message: 'EACCES', code: 'EACCES' },
  ...['Error', 'TypeError'].flatMap((name) => ['Failed to fetch', 'Failed to fetch dynamically imported module: app://x.js', 'Failed to fetch  dynamically', 'NetworkError when attempting', 'Load failed', 'The Load failed', 'failed to fetch'].map((message) => ({ name, message }))),
  ...["Error invoking remote method 'tasks:list': Error: broke", "Error invoking remote method 'tasks:list': Error: No handler registered for 'tasks:list'", "Error invoking remote method 'tasks:list': Error: An object could not be cloned."].map((message) => ({ name: 'Error', message })),
  { name: 'a name with spaces', message: 'x' }, { name: '', message: 'x' },
].map((error) => ({ ...error, stack: STACK }));

/** Each step reports an error for an operation, turns the sink on or off, or forgets. */
async function reportSteps(steps: Step[]) {
  let sentAgain = 0;
  const { result, reports } = await reporting(() => steps.map(([action, op, error, area]) => {
    if (action === 'off') failures.setRendererFailureSink(null);
    if (action === 'on') failures.setRendererFailureSink(() => { sentAgain += 1; });
    if (action === 'forget') failures.resetRendererFailureReports();
    return action === 'report' ? failures.reportRendererFailure((area ?? 'board') as 'board', op as 'load', thrown(error as Thrown)) : null;
  }));
  return [result, reports.length + sentAgain];
}
const plain: Thrown = { name: 'Error', message: 'x', stack: STACK };

// ---- A sign-in ----

type Missing = Record<string, string | null>;
interface SignIn { before: Missing; after: Missing; projectId: string | null; tasks: [string, string | null][]; failing: string[] }
async function signIn({ before, after, projectId, tasks, failing }: SignIn) {
  const requests: Request[] = [];
  const asked: unknown[] = [];
  usePrSignInStore.setState({
    missingByUrl: before,
    loadSignIns: async () => {
      // The board can change while the links are asked about.
      usePrSignInStore.setState({ missingByUrl: after });
      useProjectStore.setState({ currentProject: (projectId && { id: projectId }) as never });
      useBoardStore.setState({ tasks: tasks.map(([id, pr_url]) => task(id, { pr_url })) });
    },
  });
  useProjectStore.setState({ currentProject: null });
  useBoardStore.setState({ tasks: [] });
  const { result, reports } = await reporting(() => withMain({ tasks: { resolvePr: (...values: never[]) => { asked.push(values); return ask(requests); } } }, async () => {
    let isOver = false;
    const saved = afterSignInSaved().then(() => { isOver = true; });
    await settled();
    const before = [asked.length, isOver];
    requests.forEach((request, index) => ((failing.includes((asked[index] as string[])[0])) ? request.fail(thrown(plain)) : request.land(undefined as never)));
    await saved;
    return before;
  }));
  useProjectStore.setState({ currentProject: null });
  useBoardStore.setState({ tasks: [] });
  return [result, asked, reports.map(([, tags]) => tags)];
}
const board: SignIn['tasks'] = [['one', 'a'], ['two', 'b'], ['three', null], ['four', 'a'], ['five', 'c'], ['six', '']];

// ---- A prompt ----

type Scene = { project: { id: string; name: string } | null; page: boolean };
interface PromptStart {
  /** What the window shows when the terminal has started, and when the focus has answered. */
  atStart: Scene; atFocus: Scene;
  start: { checkoutError?: string; promptDeliveryError?: true } | string; focus: boolean | string;
  isPoppedOut: boolean; isPanelVisible: boolean; opensPanel: boolean;
}
/** Runs `body` with every store the module reads standing in, and gives the log of what it did. */
async function promptHost(body: (log: unknown[]) => unknown, scene: Scene, calls: (log: unknown[]) => Parameters<typeof withMain>[0] = () => ({})): Promise<unknown[]> {
  const log: unknown[] = [];
  const toasts = useToastStore.getState();
  const { requestCommandTerminalReveal } = useSessionStore.getState();
  useToastStore.setState({ addToast: (toast) => { log.push(['toast', toast.title, toast.message, toast.variant, toast.reported ?? null]); return 'toast'; } });
  useSessionStore.setState({ requestCommandTerminalReveal: (shown) => void log.push(['reveal', shown.id]) });
  show(scene);
  const { reports } = await reporting(() => withMain(calls(log), () => body(log)));
  log.push(...reports.map(([, tags]) => ['report', tags]));
  useToastStore.setState(toasts, true);
  useSessionStore.setState({ requestCommandTerminalReveal, commandBarVisible: false });
  usePopOutStore.getState().setOpen([]);
  show({ project: null, page: false });
  return log;
}
function show({ project, page }: Scene) {
  useProjectStore.setState({ currentProject: project as never });
  useUsageDashboardStore.setState({ statsOpen: page });
}
const promptStart = ({ atStart, atFocus, start, focus, isPoppedOut, isPanelVisible, opensPanel }: PromptStart, started: unknown) => {
  const answer = (value: unknown) => { if (typeof value === 'string') throw thrown({ ...plain, message: value }); return value; };
  return promptHost(async (log) => {
    useSessionStore.setState({ commandBarVisible: isPanelVisible });
    usePopOutStore.getState().setOpen(isPoppedOut ? ['command-terminal:p1'] : ['command-terminal:p2']);
    await prompts.startBoardPromptInBackground('p1', 'prompt', opensPanel ? (id) => void log.push(['open', id]) : undefined);
  }, { project: null, page: false }, (log) => ({
    sessions: { spawnTransient: async (...values: never[]) => { log.push(['spawn', ...values]); show(atStart); return answer(typeof start === 'string' ? start : { ...(started as object), ...start }); } },
    popOut: { focus: async (...values: never[]) => { log.push(['focus', ...values]); show(atFocus); return answer(focus); } },
  }));
};
const here = { id: 'p1', name: 'One' };
const scenes: Scene[] = [{ project: here, page: false }, { project: here, page: false }, { project: here, page: false }, { project: here, page: true }, { project: { id: 'p2', name: 'Two' }, page: false }, { project: null, page: false }];
const startAnswers: PromptStart['start'][] = [{}, {}, { checkoutError: 'The tree has changes.' }, { checkoutError: '' }, { promptDeliveryError: true }, { checkoutError: 'x', promptDeliveryError: true }, 'The disk is full.'];
const startedResult = { session: session('s9'), slot: 'slot-1', branch: 'main' };

// ---- A restart ----

interface RestartState { toastId: string | null; dismissedFor: string | null; requester: (() => void) | null; latestStaleBundles: string[] }
const { devRestartModuleState, staleBundlesOf } = hidden<{ devRestartModuleState: RestartState; staleBundlesOf: (data: unknown) => string[] }>(restart);
async function restartSteps(steps: Step[]) {
  Object.assign(devRestartModuleState, { toastId: null, dismissedFor: null, requester: null, latestStaleBundles: [] });
  const store = useToastStore.getState();
  const leaves = new Map<unknown, () => void>();
  const requests: Request[] = [];
  const log: unknown[] = [];
  const seen: unknown[] = [];
  let added = 0;
  useToastStore.setState({
    toasts: [],
    addToast: (input) => {
      added += 1;
      const id = `toast-${added}`;
      log.push(['toast', id, input.title, input.message, input.variant, input.persistent ?? false, input.action?.label ?? null, input.action?.icon ?? null]);
      if (input.persistent) useToastStore.setState((state) => ({ toasts: [...state.toasts, { ...input, id } as never] }));
      return id;
    },
  });
  await withMain({ app: { restart: () => { log.push(['restart']); return ask(requests); } } }, async () => {
    for (const [action, value] of steps) {
      const [shown] = useToastStore.getState().toasts;
      if (action === 'stale') {
        // What the module's listener does. It is only registered in a development build.
        devRestartModuleState.latestStaleBundles = staleBundlesOf(value);
        if (devRestartModuleState.requester) restart.reportMainStale(devRestartModuleState.latestStaleBundles);
      }
      if (action === 'report') restart.reportMainStale(value as string[]);
      if (action === 'enter') leaves.set(value, restart.setDevRestartRequester(() => void log.push(['asks', value])));
      if (action === 'leave') { leaves.get(value)?.(); leaves.delete(value); }
      if (action === 'request') restart.requestDevRestart();
      if (action === 'press') shown?.action?.onClick();
      if (action === 'close' && shown) { useToastStore.getState().dismissToast(shown.id); shown.onDismiss?.(); }
      if (action === 'evict' && shown) useToastStore.getState().dismissToast(shown.id);
      if (action === 'answer') requests.splice(0).forEach((request) => (value === null ? request.land(undefined as never) : request.fail(new Error(value as string))));
      await settled();
      seen.push([log.splice(0), useToastStore.getState().toasts.map(({ id }) => id)]);
    }
  });
  useToastStore.setState(store, true);
  return seen;
}
const bundles = [['main'], ['main', 'preload'], ['preload', 'main'], []];
const messages = [...bundles.map((list) => ({ bundles: list })), { bundles: ['main', 3, null] }, { bundles: 'main' }, {}, null, 'main'];
function restartStep(): Step {
  const action = pick(['stale', 'stale', 'report', 'report', 'enter', 'enter', 'leave', 'request', 'press', 'close', 'close', 'evict', 'answer']);
  if (action === 'stale') return [action, pick(messages)];
  if (action === 'report') return [action, pick(bundles)];
  if (action === 'enter' || action === 'leave') return [action, pick(['a', 'b'])];
  return action === 'answer' ? [action, pick([null, 'The disk is full.'])] : [action];
}
const states: (ActivityState | undefined)[] = ['thinking', 'idle', 'permission', undefined];

// ---- Sounds ----

const { BUILT_IN_URLS } = hidden<{ BUILT_IN_URLS: Record<string, unknown> }>(sounds);
type SoundSettings = { muted: boolean; sounds: Record<string, string>; customSounds: Record<string, string> };
const notifications = ({ muted, sounds: chosen, customSounds }: SoundSettings) => ({ ...DEFAULT_CONFIG.notifications, muted, sounds: { ...DEFAULT_CONFIG.notifications.sounds, ...chosen }, customSounds }) as typeof DEFAULT_CONFIG.notifications;
let soundTime = 1_000_000;

/** Plays through stand-ins for the page's audio, its timers and its clock. */
async function soundSteps(steps: Step[], settings: SoundSettings) {
  // The module keeps its state from case to case, so each one starts long after the last.
  soundTime += 1_000_000;
  let now = soundTime;
  const log: unknown[] = [];
  const seen: unknown[] = [];
  const reads: Request[] = [];
  const players: FakeAudio[] = [];
  const timers = new Map<number, { at: number; run: () => void }>();
  let lastTimer = 0;
  // A finish can run twice, and then the original lets go of the same address twice.
  const openUrls = new Set<unknown>();
  class FakeAudio {
    readonly listeners = new Map<string, () => void>();
    readonly started: Request[] = [];
    isStopped = false;
    constructor(readonly source: unknown) {
      players.push(this);
      log.push(['open', Object.entries(BUILT_IN_URLS).find(([, url]) => url === source)?.[0] ?? (source as { bytes: number[] }).bytes]);
    }
    play() { log.push(['play']); return ask(this.started); }
    // A second stop does nothing on a page, so only the first is written down.
    pause() {
      if (!this.isStopped) log.push(['stop', players.indexOf(this)]);
      this.isStopped = true;
      this.started.splice(0).forEach((request) => request.fail(new Error('stopped')));
    }
    addEventListener(name: string, listener: () => void) { this.listeners.set(name, listener); }
    removeEventListener(name: string) { this.listeners.delete(name); }
  }
  const before = { Audio: globalThis.Audio, setTimeout: globalThis.setTimeout, clearTimeout: globalThis.clearTimeout };
  const { now: realNow } = Date;
  const { createObjectURL, revokeObjectURL } = URL;
  const { warn } = console;
  const { config } = useConfigStore.getState();
  Object.assign(globalThis, {
    Audio: FakeAudio,
    setTimeout: (run: () => void, wait: number) => { lastTimer += 1; timers.set(lastTimer, { at: now + wait, run }); return lastTimer; },
    clearTimeout: (id: number) => timers.delete(id),
  });
  Object.assign(URL, { createObjectURL: (blob: { bytes: number[] }) => { openUrls.add(blob); return blob; }, revokeObjectURL: (url: unknown) => openUrls.delete(url) });
  const { Blob: RealBlob } = globalThis;
  Object.assign(globalThis, { Blob: class { bytes: number[]; constructor([bytes]: [number[]]) { this.bytes = bytes; } } });
  Date.now = () => now;
  console.warn = () => {};
  useConfigStore.setState({ config: { ...config, notifications: notifications(settings) } });
  try {
    await withMain({ notifications: { readSound: (event: string) => { log.push(['read', event]); return ask(reads); } } }, async () => {
      for (const [action, first, second] of [...steps, ['event', 'onAgentIdle'], ['advance', 20_000]] as Step[]) {
        if (action === 'event') sounds.playEventSound(first as NotificationEventKey);
        if (action === 'preview') sounds.previewEventSound(first as NotificationEventKey, second as NotificationSound);
        if (action === 'advance') { now += first as number; for (const [id, timer] of [...timers]) if (timer.at <= now) { timers.delete(id); timer.run(); } }
        const read = action === 'read' ? reads.shift() : undefined;
        if (read) { if (typeof first === 'string') read.fail(new Error(first)); else read.land(first as never); }
        const last = players.at(-1);
        if (action === 'started') last?.started.splice(0).forEach((request) => (first === null ? request.land(undefined as never) : request.fail(new Error(first as string))));
        if (action === 'over') last?.listeners.get(first as string)?.();
        await settled();
        seen.push(log.splice(0));
      }
    });
  } finally {
    Object.assign(globalThis, before, { Blob: RealBlob });
    Object.assign(URL, { createObjectURL, revokeObjectURL });
    Date.now = realNow;
    console.warn = warn;
    useConfigStore.setState({ config });
  }
  return [seen, players.filter((player) => !player.isStopped).length + openUrls.size];
}
const events = ['onAgentIdle', 'onAgentCrash', 'onPlanComplete', 'onWorkflowComplete', 'onWorkflowStalled'];
const chosen: SoundSettings = {
  muted: false,
  sounds: { onAgentIdle: 'chime', onAgentCrash: 'custom', onPlanComplete: 'system', onWorkflowComplete: 'tick', onWorkflowStalled: 'later', onSpawnStalled: 'custom' },
  customSounds: { onAgentCrash: 'mine.wav' },
};
function soundStep(): Step {
  const action = pick(['event', 'event', 'event', 'preview', 'advance', 'advance', 'read', 'read', 'started', 'over']);
  if (action === 'event') return [action, pick(events)];
  if (action === 'preview') return [action, pick(events), pick(['chime', 'rise', 'fall', 'tick', 'custom', 'custom', 'off', 'system'])];
  if (action === 'advance') return [action, pick([1, 1499, 1500, 9_999, 10_000])];
  if (action === 'read') return [action, pick([[1, 2], [3], null, 'gone'])];
  return action === 'started' ? [action, pick([null, null, 'cannot play'])] : [action, pick(['ended', 'error'])];
}
const soundScripts = (count: number): [Step[], SoundSettings][] => Array.from({ length: count }, () => [Array.from({ length: 16 }, soundStep), chosen]);

function gateSteps(windowMs: number | undefined, steps: [NotificationEventKey, number, boolean][]) {
  const mayPlay = sounds.createSoundGate(windowMs);
  return steps.map(([event, now, isPlaying]) => mayPlay(event, now, isPlaying));
}
let gateTime = 0;
const gateScript = () => Array.from({ length: 20 }, (): [NotificationEventKey, number, boolean] => {
  gateTime += pick([0, 1, 700, 1499, 1500]);
  return [pick(events) as NotificationEventKey, gateTime, next(4) === 0];
});

const all = {
  'renderer-failure': {
    call: async (error: Thrown) => {
      const { result, reports } = await reporting(() => failures.reportRendererFailure('board', 'load', thrown(error), { board: { stage: 'read' } }));
      return [result, reports];
    },
    inputs: each(thrownErrors),
  },
  // A thrown text brings no stack, so the report holds the recorder's own, which is left out.
  'renderer-failure-text': {
    call: async (error: Thrown) => {
      const { reports } = await reporting(() => failures.reportRendererFailure('board', 'load', thrown(error)));
      return reports.map(([copy, ...more]) => [(copy as Error).name, (copy as Error).message, ...more]);
    },
    inputs: each([{ name: null, message: 'secret words' }, { name: null, message: 'Failed to fetch' }]),
  },
  'renderer-failure-steps': {
    call: reportSteps,
    inputs: each<Step[]>([
      [['report', 'load', plain], ['report', 'load', plain], ['report', 'save', plain], ['report', 'load', { ...plain, name: 'RangeError' }], ['forget'], ['report', 'load', plain], ['off'], ['report', 'other', plain]],
      [...Array.from({ length: 27 }, (_, index): Step => ['report', 'load', { ...plain, name: `Kind${index}Error` }]), ['report', 'load', { ...plain, name: 'Kind0Error' }], ['forget'], ['report', 'load', { ...plain, name: 'Kind26Error' }]],
      [['off'], ['report', 'load', plain]],
      // Another area, a sink that comes back, and an expected failure that leaves its key free.
      [['report', 'load', plain], ['report', 'load', plain, 'pr-sign-in'], ['report', 'load', plain, 'pr-sign-in'], ['off'], ['report', 'save', plain], ['on'], ['report', 'save', plain], ['report', 'load', plain]],
      [['report', 'load', { ...plain, name: 'TypeError', message: 'Failed to fetch' }], ['report', 'load', { ...plain, name: 'TypeError' }], ['report', 'load', { ...plain, name: 'TypeError' }]],
    ]),
  },

  'after-sign-in-saved': {
    call: signIn,
    inputs: each<SignIn>([
      { before: { a: 'GitHub', b: 'GitLab', c: null }, after: { a: null, b: 'GitLab', c: null }, projectId: 'p1', tasks: board, failing: [] },
      { before: { a: 'GitHub', b: 'GitLab', c: 'Jira' }, after: { a: null, b: null, c: null }, projectId: null, tasks: board, failing: ['two', 'five'] },
      { before: { a: 'GitHub' }, after: {}, projectId: 'p1', tasks: board, failing: [] }, { before: {}, after: { a: null }, projectId: 'p1', tasks: board, failing: [] },
      { before: { a: 'GitHub' }, after: { a: 'GitHub' }, projectId: 'p1', tasks: board, failing: [] }, { before: { z: 'GitHub', '': 'x' }, after: { z: null, '': null }, projectId: 'p1', tasks: board, failing: ['six'] },
    ]),
  },

  'board-prompt-start': {
    call: promptStart,
    inputs: Array.from({ length: 160 }, (): [PromptStart, unknown] => [{
      atStart: pick(scenes), atFocus: pick(scenes), start: pick(startAnswers), focus: pick([true, false, false, 'The window is gone.']),
      isPoppedOut: next(2) === 0, isPanelVisible: next(2) === 0, opensPanel: next(2) === 0,
    }, startedResult]),
  },
  'board-prompt-toasts': {
    call: (project: Scene['project']) => promptHost(() => { prompts.toastBoardPromptFailed('p1', new Error('The disk is full.')); prompts.toastNoTerminalForBoardPrompt(); }, { project, page: true }),
    inputs: each(scenes.map(({ project }) => project)),
  },

  'dev-restart': { call: restartSteps, inputs: each(Array.from({ length: 80 }, () => Array.from({ length: 16 }, restartStep))) },
  'count-working-agents': {
    call: (sessions: ReturnType<typeof session>[], sessionActivity: Record<string, ActivityState>) => {
      const before = useSessionStore.getState();
      useSessionStore.setState({ sessions, sessionActivity });
      const count = restart.countWorkingAgents();
      useSessionStore.setState(before, true);
      return count;
    },
    inputs: [
      ...states.flatMap((state) => (['running', 'queued', 'exited'] as const).map((status) => [[session('a', { status })], state ? { a: state } : {}])),
      [[session('a'), session('b'), session('c', { status: 'suspended' })], { a: 'thinking', b: 'thinking', c: 'thinking' }], [[], { a: 'thinking' }],
    ] as never,
  },

  'sound-gate': { call: gateSteps, inputs: [...Array.from({ length: 20 }, () => [null, gateScript()]), [100, gateScript()]].map(([windowMs, steps]) => (windowMs === null ? [undefined, steps] : [windowMs, steps])) as never },
  'event-sounds': {
    call: soundSteps,
    inputs: [
      ...soundScripts(160), [[['event', 'onAgentIdle'], ['preview', 'onAgentIdle', 'rise'], ['preview', 'onAgentCrash', 'custom']], { ...chosen, muted: true }],
      [[['event', 'onSpawnStalled'], ['event', 'onAgentIdle'], ['started', null], ['over', 'ended'], ['advance', 1500], ['event', 'onAgentIdle']], chosen],
      [[['event', 'onAgentIdle'], ['started', null], ['advance', 9_999], ['advance', 1], ['event', 'onAgentIdle']], chosen],
    ] as [Step[], SoundSettings][],
  },
  'notification-config-now': {
    call: (settings: SoundSettings) => {
      const { config } = useConfigStore.getState();
      useConfigStore.setState({ config: { ...config, notifications: notifications(settings) } });
      const answer = sounds.notificationConfigNow();
      useConfigStore.setState({ config });
      return answer;
    },
    inputs: each([chosen, { ...chosen, muted: true }]),
  },
};

// They share the seed and the helpers above, so they stay here. Their tests are in the crates that gather them: the
// backlog and the app.
const { 'after-sign-in-saved': afterSignIn, 'sound-gate': soundGate, 'event-sounds': eventSounds, 'notification-config-now': notificationConfigNow, ...own } = all;
export const afterSignInEntry = { 'after-sign-in-saved': afterSignIn };
export const soundEntries = { 'sound-gate': soundGate, 'event-sounds': eventSounds, 'notification-config-now': notificationConfigNow };
export default own;
