import type { Scenario, Step } from './scenario';

const attach: Step = { call: 'attachDebugger' };
const detach: Step = { call: 'detachDebugger' };
const everything: Step = { read: ['attached', 'console', 'dialogs', 'dialogResponse', 'network', 'throttle', 'metrics', 'authenticator'] };
const throttle: Step = { read: ['throttle'] };

const slow = { offline: false, latencyMs: 562.5, downloadBytesPerSecond: 180000, uploadBytesPerSecond: 84375 };
const setNetwork: Step = { call: 'setNetworkConditions', args: [slow] };
const liftNetwork: Step = { call: 'setNetworkConditions', args: [null] };
const setCpu = (rate: number): Step => ({ call: 'setCpuThrottlingRate', args: [rate] });
const hold = (...rules: [string, number][]): Step => ({
  call: 'setRequestHolds',
  args: [rules.map(([urlContains, delayMs]) => ({ urlContains, delayMs }))],
});
const paused = (requestId: string, url: string, session = ''): Step => ({
  emit: 'Fetch.requestPaused',
  params: { requestId, request: { url } },
  session,
});
const frame = (sessionId: string, parent = ''): Step => ({
  emit: 'Target.attachedToTarget',
  params: { sessionId, targetInfo: { type: 'iframe' }, waitingForDebugger: true },
  session: parent,
});
const frameGone = (sessionId: string, parent = ''): Step => ({ emit: 'Target.detachedFromTarget', params: { sessionId }, session: parent });
const dialog = (params: { type?: string; message?: string; defaultPrompt?: string; url?: string }): Step => ({ emit: 'Page.javascriptDialogOpening', params });
// In the order kangentic_browser_handle_dialog writes them.
const arm = ({ accept, once, promptText }: { accept: boolean; once: boolean; promptText?: string }): Step => ({
  call: 'setDialogResponse',
  args: [{ accept, promptText, once }],
});
const sent = (requestId: string, over: Record<string, string | number | { url?: string; method?: string }> = {}): Step => ({
  emit: 'Network.requestWillBeSent',
  params: { requestId, request: { url: `http://localhost:3000/${requestId}`, method: 'GET' }, type: 'Fetch', timestamp: 100, ...over },
});
const log = (text: string, over: Record<string, string | number> = {}): Step => ({
  emit: 'Console.messageAdded',
  params: { message: { level: 'log', text, url: 'http://localhost:3000/', line: 7, ...over } },
});

export const attaching: Scenario[] = [
  { steps: [everything, attach, everything, attach, { call: 'waitForDialogInterception' }, { call: 'ensureFocusEmulation' }, { call: 'ensureFocusEmulation' }] },
  { steps: [{ refuseAttach: true }, attach, { read: ['attached'] }, { refuseAttach: false }, attach, { read: ['attached'] }] },
  // Nothing is attached, so nothing is sent and nothing throws.
  {
    steps: [
      { call: 'waitForDialogInterception' }, { call: 'ensureFocusEmulation' }, detach, { call: 'ensureVirtualAuthenticator' },
      { call: 'removeVirtualAuthenticator' }, { call: 'setDeviceMetrics', args: [{ width: 800, height: 600, deviceScaleFactor: 0 }] },
      { call: 'clearDeviceMetrics' }, setNetwork, setCpu(4), hold(['api', 100]), arm({ accept: true, once: true }), everything,
    ],
  },
  // A drive waits until dialogs are ours, however long that takes, and a refusal does not stop it.
  { replies: [{ on: 'Page.enable', afterMs: 40 }], steps: [attach, { call: 'waitForDialogInterception' }, { advance: 50 }, { call: 'waitForDialogInterception' }] },
  { replies: [{ on: 'Page.enable', afterMs: 40, refuse: 'no' }], steps: [attach, { call: 'waitForDialogInterception' }, { advance: 50 }] },
  { replies: [{ on: 'Page.enable', never: true }], steps: [attach, { call: 'waitForDialogInterception' }, { advance: 50 }] },
  { replies: ['Console', 'DOM', 'Runtime', 'CSS', 'Network'].map((domain) => ({ on: `${domain}.enable`, refuse: 'no' })), steps: [attach, { read: ['attached'] }] },
  // A new session starts over.
  {
    steps: [
      attach, log('before'), arm({ accept: true, once: false }), setNetwork, setCpu(4), { call: 'ensureFocusEmulation' }, { call: 'ensureVirtualAuthenticator' },
      { call: 'setDeviceMetrics', args: [{ width: 800, height: 600, deviceScaleFactor: 0 }] }, sent('one'), everything, detach, everything, attach, everything,
      { call: 'ensureFocusEmulation' }, { call: 'ensureVirtualAuthenticator' }, log('after'), dialog({ type: 'confirm' }), everything,
    ],
  },
  { steps: [attach, { destroy: true }, detach, { read: ['attached'] }] },
  { steps: [attach, { drop: true }, everything, { call: 'ensureFocusEmulation' }, detach] },
  // The original keeps listening on a session the browser ended. After the next attach the old one answers
  // each dialog first, with the way it was armed, and holds requests by its own rules.
  {
    steps: [
      attach, arm({ accept: true, once: false, promptText: 'old' }), hold(['api', 50], ['slow', 500]), paused('r1', 'http://a/api'), { drop: true }, throttle,
      attach, dialog({ type: 'prompt', message: 'Name?' }), paused('r2', 'http://a/api'), paused('r3', 'http://a/other'), frame('f1'), { advance: 60 },
      log('both hear it'), { read: ['console', 'dialogs', 'throttle'] }, detach, { read: ['attached'] }, { advance: 500 },
      attach, dialog({ type: 'alert' }), { read: ['dialogs'] },
    ],
  },
  // A detach of ours reaches the old session too, and ends what it was holding.
  {
    steps: [
      attach, hold(['api', 50]), { drop: true }, attach, paused('r1', 'http://a/api'), { advance: 10 }, detach, { advance: 100 }, attach,
      paused('r2', 'http://a/api'), { advance: 100 },
    ],
  },
  // An end that comes from the browser reaches the old session and the new one, and stops what both hold.
  {
    steps: [
      attach, hold(['api', 50]), { drop: true }, attach, hold(['api', 50]), paused('r1', 'http://a/api'), { drop: true }, attach, { advance: 60 },
      { read: ['attached'] },
    ],
  },
];

export const pageEvents: Scenario[] = [
  {
    steps: [
      attach, log('hello'), log('w', { level: 'warning' }), ...['warn', 'error', 'info', 'debug', 'verbose'].map((level) => log(level, { level })),
      { emit: 'Console.messageAdded', params: { message: {} } }, { advance: 1234 }, log('later', { line: 0 }), { read: ['console'] },
    ],
  },
  { steps: [attach, ...Array.from({ length: 503 }, (_, index) => log(`line ${index}`)), { read: ['console'] }] },
  // Every dialog is answered, whatever it is.
  {
    steps: [
      attach, dialog({ type: 'confirm', message: 'Delete?', url: 'http://a/' }), dialog({ type: 'alert' }), dialog({ type: 'beforeunload' }),
      dialog({ type: 'prompt', message: 'Name?', defaultPrompt: 'Ann' }), dialog({ type: 'odd' }), dialog({}), { read: ['dialogs', 'dialogResponse'] },
    ],
  },
  {
    steps: [
      attach, arm({ accept: true, once: true, promptText: 'Bob' }), { read: ['dialogResponse'] }, dialog({ type: 'prompt' }), { read: ['dialogResponse'] }, dialog({ type: 'prompt' }),
      arm({ accept: true, once: false }), dialog({ type: 'prompt' }), dialog({ type: 'confirm' }), arm({ accept: false, once: true, promptText: 'unsent' }), dialog({ type: 'prompt' }),
      { read: ['dialogs', 'dialogResponse'] },
    ],
  },
  { replies: [{ on: 'Page.handleJavaScriptDialog', refuse: 'gone' }], steps: [attach, dialog({ type: 'alert' }), { read: ['dialogs'] }] },
  { steps: [attach, ...Array.from({ length: 23 }, (_, index) => dialog({ message: `dialog ${index}` })), { read: ['dialogs'] }] },
  {
    steps: [
      attach, dialog({ type: 'confirm' }), { call: 'dismissedBeforeunloadSince', args: [0] }, { advance: 100 }, dialog({ type: 'beforeunload' }),
      { call: 'dismissedBeforeunloadSince', args: [1767225600100] }, { call: 'dismissedBeforeunloadSince', args: [1767225600101] },
      { advance: 100 }, arm({ accept: true, once: true }), dialog({ type: 'beforeunload' }), { call: 'dismissedBeforeunloadSince', args: [1767225600101] },
    ],
  },
  {
    steps: [
      attach, sent('a'), sent('b', { type: 'Document', timestamp: 100.25 }), { advance: 5 }, { emit: 'Network.requestWillBeSent', params: { requestId: 'bare' } },
      { emit: 'Network.requestWillBeSent', params: { request: { url: 'http://no-id/' } } }, { emit: 'Network.requestWillBeSent', params: { requestId: '' } }, { read: ['network'] },
      { emit: 'Network.responseReceived', params: { requestId: 'b', response: { status: 200 }, timestamp: 100.3745 } },
      { emit: 'Network.responseReceived', params: { requestId: 'b', response: { status: 500 }, timestamp: 101 } },
      { emit: 'Network.loadingFailed', params: { requestId: 'a', errorText: 'net::ERR_ABORTED', timestamp: 99.9995 } },
      { emit: 'Network.loadingFailed', params: { requestId: 'bare', errorText: 'net::ERR_FAILED', timestamp: 100 } },
      { emit: 'Network.loadingFailed', params: { requestId: 'unknown', errorText: 'x' } }, { emit: 'Network.loadingFailed', params: {} }, { read: ['network'] },
    ],
  },
  // A request sent again after a redirect keeps its place and starts over.
  { steps: [attach, sent('a'), sent('b'), sent('a', { timestamp: 200 }), { read: ['network'] }, { emit: 'Network.responseReceived', params: { requestId: 'a', timestamp: 200.0125 } }, { read: ['network'] }] },
  { steps: [attach, ...Array.from({ length: 302 }, (_, index) => sent(`r${index}`)), { emit: 'Network.responseReceived', params: { requestId: 'r0' } }, { emit: 'Network.responseReceived', params: { requestId: 'r2' } }, { read: ['network'] }] },
  {
    steps: [
      attach, ...Array.from({ length: 303 }, (_, index): Step[] => [sent(`r${index}`), { emit: 'Network.responseReceived', params: { requestId: `r${index}`, response: { status: 204 } } }]).flat(),
      { read: ['network'] },
    ],
  },
  { steps: [attach, { emit: 'Page.loadEventFired', params: {} }, everything] },
];

export const throttling: Scenario[] = [
  { steps: [attach, liftNetwork, setNetwork, throttle, setNetwork, liftNetwork, throttle, liftNetwork] },
  { steps: [attach, { call: 'setNetworkConditions', args: [{ offline: true, latencyMs: 0, downloadBytesPerSecond: -1, uploadBytesPerSecond: -1 }] }, throttle] },
  { steps: [attach, setCpu(1), setCpu(4), setCpu(4), setNetwork, setCpu(1.5), setCpu(1), throttle, liftNetwork, throttle] },
  { replies: [{ on: 'Network.emulateNetworkConditions', refuse: 'no' }], steps: [attach, setNetwork, throttle] },
  { replies: [{ on: 'Emulation.setCPUThrottlingRate', refuse: 'no', times: 1 }], steps: [attach, setCpu(4), throttle, setCpu(4), throttle] },
  { replies: [{ on: 'Fetch.enable', refuse: 'no' }], steps: [attach, hold(['api', 100]), throttle, paused('r1', 'http://a/api')] },
  { replies: [{ on: 'Fetch.disable', refuse: 'no' }], steps: [attach, hold(['api', 100]), paused('r1', 'http://a/api'), hold(), throttle, paused('r2', 'http://a/api'), { advance: 100 }] },
  { replies: [{ on: 'Fetch.enable', times: 1 }, { on: 'Fetch.enable', refuse: 'no' }], steps: [attach, hold(['api', 100]), hold(['img', 5]), throttle] },
  { replies: [{ on: 'Target.setAutoAttach', refuse: 'no', times: 1 }], steps: [attach, setNetwork, throttle, setCpu(2), throttle] },
  { replies: [{ on: 'Target.setAutoAttach', times: 1 }, { on: 'Target.setAutoAttach', refuse: 'no' }], steps: [attach, setNetwork, frame('f1'), { advance: 1 }, liftNetwork, throttle] },
  // Holds: by delay, by the first rule that matches, and never one left behind.
  {
    steps: [
      attach, hold(['api', 100], ['api/slow', 9000], ['', 20]), paused('r1', 'http://a/api/slow'), paused('r2', 'http://a/img'), throttle, { advance: 19 }, throttle, { advance: 1 }, throttle,
      { advance: 80 }, throttle,
    ],
  },
  { steps: [attach, hold(['api', 100]), paused('r1', 'http://a/img'), { emit: 'Fetch.requestPaused', params: { request: { url: 'http://a/api' } } }, { emit: 'Fetch.requestPaused', params: { requestId: 'r2' } }, throttle] },
  { steps: [attach, paused('r1', 'http://a/api'), hold(), hold(['api', 0]), paused('r2', 'http://a/api'), { advance: 1 }, hold(['api', 2.9]), paused('r3', 'http://a/api'), { advance: 3 }, throttle] },
  { steps: [attach, hold(['api', 5000]), paused('r1', 'http://a/api'), paused('r2', 'http://a/api'), { advance: 10 }, hold(), throttle, { advance: 5000 }] },
  // A request paused again under the same id keeps both timers, as the original does.
  { steps: [attach, hold(['api', 50]), paused('r1', 'http://a/api'), { advance: 20 }, paused('r1', 'http://a/api'), { advance: 30 }, throttle, { advance: 20 }, throttle] },
  // Nothing stops that first timer, not even our own detach. It goes off on the next connection.
  { steps: [attach, hold(['api', 50]), paused('r1', 'http://a/api'), { advance: 20 }, paused('r1', 'http://a/api'), detach, attach, { advance: 60 }, throttle] },
  { replies: [{ on: 'Fetch.continueRequest', refuse: 'gone' }], steps: [attach, hold(['api', 10]), paused('r1', 'http://a/api'), paused('r2', 'http://a/other'), { advance: 10 }, throttle] },
  { steps: [attach, hold(['api', 50]), paused('r1', 'http://a/api'), { drop: true }, { advance: 60 }] },
  { steps: [attach, hold(['api', 50]), paused('r1', 'http://a/api'), detach, { advance: 60 }] },
  { steps: [attach, hold(['api', 50]), paused('r1', 'http://a/api'), { destroy: true }, { advance: 60 }] },
  { steps: [attach, hold(['a', 50]), paused('r1', 'http://a/a'), hold(['b', 50]), throttle, paused('r2', 'http://b/b'), throttle, hold(), hold(['c', 50]), throttle, { advance: 50 }] },
  { steps: [attach, hold(['*.js?v=\\', 10], ['plain', 10])] },
];

export const frames: Scenario[] = [
  // Every setting in force goes to a new frame a moment after it is announced, and then it runs.
  { steps: [attach, setNetwork, setCpu(4), hold(['api', 100]), frame('f1'), throttle, { advance: 1 }, frame('f2', 'f1'), { advance: 1 }, throttle] },
  { steps: [attach, setCpu(4), frame('f1'), frame('f2'), frame('n1', 'f1'), { advance: 1 }, setNetwork, setCpu(1), liftNetwork, throttle] },
  { replies: ['Network.enable', 'Console.enable', 'Emulation.setCPUThrottlingRate', 'Target.setAutoAttach'].map((method) => ({ on: `f1:${method}`, refuse: 'no' })), steps: [attach, setCpu(4), frame('f1'), { advance: 1 }] },
  { replies: ['Network.enable', 'Console.enable', 'Emulation.setCPUThrottlingRate', 'Target.setAutoAttach'].map((method) => ({ on: `f1:${method}`, never: true })), steps: [attach, setCpu(4), frame('f1'), { advance: 1 }, throttle] },
  // Announced with nothing in force: it runs, and it is let go.
  { steps: [attach, frame('f1'), { advance: 1 }, throttle] },
  { steps: [attach, setCpu(4), frame('f1'), { advance: 1 }, frame('n1', 'f1'), setCpu(1), { advance: 1 }, throttle] },
  { replies: [{ on: 'f1:Runtime.runIfWaitingForDebugger', refuse: 'gone' }, { on: 'Target.detachFromTarget', refuse: 'gone' }], steps: [attach, frame('f1'), { advance: 1 }, throttle] },
  { steps: [attach, setCpu(4), frame('f1'), frameGone('f1'), { advance: 1 }, throttle] },
  { steps: [attach, setCpu(4), frame('f1'), { destroy: true }, { advance: 1 }] },
  { steps: [attach, setCpu(4), frame('f1'), detach, { advance: 1 }] },
  { steps: [attach, setCpu(4), frame('f1'), detach, attach, { advance: 1 }, throttle] },
  // Holds set after a frame came reach it too.
  { steps: [attach, setCpu(4), frame('f1'), { advance: 1 }, hold(['api', 100]), throttle] },
  // A frame inside a frame is let go through that one.
  { replies: [{ on: 'Fetch.disable', afterMs: 20 }], steps: [attach, hold(['api', 100]), frame('f1'), { advance: 1 }, hold(), frame('f2', 'f1'), { advance: 1 }, throttle, { advance: 30 }, throttle] },
  { steps: [attach, setCpu(4), frame('f1'), { drop: true }, throttle, attach, { advance: 1 }, throttle] },
  // A frame takes the frames inside it along.
  { steps: [attach, hold(['api', 50]), frame('f1'), frame('f2', 'f1'), frame('f3', 'f2'), frame('f4'), { advance: 1 }, paused('r1', 'http://a/api', 'f3'), paused('r1', 'http://a/api', 'f4'), paused('r1', 'http://a/api'), throttle, frameGone('f1'), throttle, frameGone('f1'), { advance: 60 }, throttle] },
  { steps: [attach, hold(['api', 50]), frame('f1'), { advance: 1 }, paused('r1', 'http://a/api', 'f1'), paused('r2', 'http://a/img', 'f1'), { advance: 50 }, paused('r3', 'http://a/api', 'f1'), hold(), throttle] },
  { steps: [attach, setCpu(4), { emit: 'Target.attachedToTarget', params: {} }, { emit: 'Target.detachedFromTarget', params: {} }, { advance: 1 }, throttle] },
  // A frame that never answers costs a setter two seconds and no more.
  { replies: [{ on: 'f1:Network.emulateNetworkConditions', never: true }, { on: 'f2:Network.emulateNetworkConditions', afterMs: 500 }], steps: [attach, setCpu(4), frame('f1'), frame('f2'), { advance: 1 }, setNetwork, { advance: 2010 }, throttle] },
  { replies: [{ on: 'f1:Emulation.setCPUThrottlingRate', refuse: 'gone' }, { on: 'f2:Emulation.setCPUThrottlingRate', afterMs: 30 }], steps: [attach, setNetwork, frame('f1'), frame('f2'), { advance: 1 }, setCpu(2), { advance: 40 }] },
  { replies: [{ on: 'Target.detachFromTarget', refuse: 'gone' }], steps: [attach, setCpu(4), frame('f1'), { advance: 1 }, setCpu(1), throttle] },
  // What a frame logs and loads is in the page's lists.
  { steps: [attach, setCpu(4), frame('f1'), { ...log('from a frame'), session: 'f1' } as Step, { ...sent('fr'), session: 'f1' } as Step, { read: ['console', 'network'] }] },
  // The answer to a throttle arrives after the session it was for is gone.
  { replies: [{ on: 'Network.emulateNetworkConditions', afterMs: 20 }], steps: [attach, setNetwork, detach, { advance: 30 }, attach, throttle] },
];

const install: Step = { call: 'ensureVirtualAuthenticator' };
const remove: Step = { call: 'removeVirtualAuthenticator' };
const armed: Step = { read: ['authenticator'] };
const slowInstall = { on: 'WebAuthn.addVirtualAuthenticator', afterMs: 20 };

export const passkeys: Scenario[] = [
  { steps: [attach, remove, install, armed, install, remove, armed, remove, install] },
  { replies: [{ on: 'WebAuthn.enable', refuse: 'no', times: 1 }], steps: [attach, install, armed, install, armed] },
  { replies: [{ on: 'WebAuthn.addVirtualAuthenticator', refuse: 'no', times: 1 }], steps: [attach, install, armed, remove, install, armed] },
  { replies: [slowInstall], steps: [attach, install, { advance: 5 }, install, armed, { advance: 20 }] },
  { replies: [slowInstall], steps: [attach, install, remove, armed, { advance: 25 }, armed] },
  { replies: [slowInstall], steps: [attach, install, remove, { advance: 5 }, install, armed, { advance: 30 }, armed, remove] },
  { replies: [slowInstall], steps: [attach, install, remove, { destroy: true }, { advance: 25 }] },
  { replies: [slowInstall], steps: [attach, install, remove, { drop: true }, { advance: 25 }] },
  { replies: [slowInstall], steps: [attach, install, remove, { drop: true }, attach, { advance: 25 }, armed] },
  // Whoever waits for an install under way hears that it failed.
  { replies: [{ ...slowInstall, refuse: 'no', times: 1 }], steps: [attach, install, { advance: 5 }, install, { advance: 25 }, armed, install, armed] },
  { steps: [attach, install, { destroy: true }, remove, armed] },
  { replies: [{ on: 'WebAuthn.disable', refuse: 'gone' }], steps: [attach, install, remove, armed] },
  { replies: [{ ...slowInstall, refuse: 'no', times: 1 }], steps: [attach, install, remove, install, { advance: 25 }, armed, remove] },
  { replies: [{ ...slowInstall, times: 1 }, { on: 'WebAuthn.addVirtualAuthenticator', afterMs: 60 }], steps: [attach, install, remove, install, { advance: 25 }, armed, remove, { advance: 60 }, armed] },
];

const size = (width: number, height: number, deviceScaleFactor: number): Step => ({ call: 'setDeviceMetrics', args: [{ width, height, deviceScaleFactor }] });
const metrics: Step = { read: ['metrics'] };

export const viewports: Scenario[] = [
  { steps: [attach, { call: 'clearDeviceMetrics' }, size(1920, 1080, 0), metrics, size(740, 463, 2.162162), metrics, { call: 'clearDeviceMetrics' }, metrics, { call: 'clearDeviceMetrics' }] },
  { replies: [{ on: 'Emulation.setDeviceMetricsOverride', refuse: 'no', times: 1 }], steps: [attach, size(800, 600, 1), metrics, size(801, 600, 1), metrics] },
  { replies: [{ on: 'Emulation.clearDeviceMetricsOverride', refuse: 'no', times: 1 }], steps: [attach, size(800, 600, 1), { call: 'clearDeviceMetrics' }, metrics, { call: 'clearDeviceMetrics' }, metrics] },
  { replies: [{ on: 'Emulation.setDeviceMetricsOverride', afterMs: 10 }], steps: [attach, size(800, 600, 1), metrics, { advance: 10 }, metrics, { drop: true }, metrics] },
];
