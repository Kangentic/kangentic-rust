import { mock } from 'node:test';
import { HostRouter, type RoutedCore } from '../../../../../src/main/remote/host-router';
import { createLiveSpawnRefusalSettler, isClearedRefusal, siblingHostRemoval, unsettledRefusal } from '../../../../../src/main/remote/live-spawn-refusal';
import { PortForwardPlan } from '../../../../../src/main/remote/port-forward-plan';
import { remoteHostReporter } from '../../../../../src/main/remote/remote-report';
import type { RemoteHostRequest } from '../../../../../src/main/remote/protocol/messages';
import { describeError, settle } from './host-access';

const START_MS = 1_000_000;

// ---- The router, over links that never open, or that fail to.

interface RouterSetting { dialFails?: string; children?: number }
type RouterStep =
  | { do: 'command'; command: Record<string, unknown> }
  | { do: 'request'; as: string; method: string; params: unknown; timeoutMs?: number }
  | { do: 'port'; id: number }
  | { do: 'quit' }
  | { do: 'look' }
  | { do: 'advance'; ms: number };

async function runRouter(setting: RouterSetting, steps: RouterStep[]): Promise<unknown> {
  mock.timers.enable({ apis: ['setTimeout', 'setInterval', 'Date'], now: START_MS });
  const told: unknown[] = [];
  const answers: unknown[] = [];
  const tell = (key: string, value: unknown, list = told): void => { list.push({ at: Date.now() - START_MS, [key]: value }); };
  const core = {
    handleCommand: (command: unknown) => tell('command', command),
    handleRequest: async (method: string, params: unknown) => { tell('request', [method, params]); return 'from here'; },
    attachRendererPort: (id: number) => tell('port', id),
    noteRemoteActivity: (sessionId: string, activity: string) => tell('activity', [sessionId, activity]),
    noteRemoteSessionEnded: (sessionId: string) => tell('ended', sessionId),
    liveChildCount: setting.children ?? 0,
  };
  const router = new HostRouter({
    core: core as unknown as RoutedCore,
    emit: (event) => tell('event', event),
    connectTo: (connection) => {
      tell('dials', connection);
      return async () => { if (setting.dialFails !== undefined) throw new Error(setting.dialFails); return new Promise(() => {}); };
    },
    log: (line) => tell('log', line),
    reconnect: { initialDelayMs: 100, maxDelayMs: 400 },
  });
  try {
    for (const step of steps) {
      switch (step.do) {
        case 'command': router.handleCommand(step.command as never); break;
        case 'request':
          void router.handleRequest(step.method as never, step.params as never, step.timeoutMs === undefined ? undefined : { timeoutMs: step.timeoutMs }).then(
            (answer: unknown) => tell('answer', [step.as, answer], answers),
            (error: unknown) => tell('refused', [step.as, describeError(error)], answers),
          );
          break;
        case 'port': router.attachRendererPort(step.id, { postMessage: () => {}, on: () => {}, start: () => {}, close: () => {} } as never); break;
        case 'quit': router.beginShutdown(); break;
        case 'look': tell('look', [router.liveChildCount, router.hub.linkOf('host-a-long-name')?.state ?? null, router.hub.hostOfSession('s1') ?? null]); break;
        case 'advance': for (let passed = 0; passed < step.ms; passed += 1) { mock.timers.tick(1); await settle(); } break;
      }
      await settle();
    }
    return { told, answers };
  } finally {
    mock.timers.reset();
  }
}

const HOST = 'host-a-long-name';
const connection = { sshPath: 'ssh', args: ['-o', 'BatchMode=yes', 'dev@lab'], remoteCommand: 'relay', installId: 'install-a', label: 'a test computer' };
const command = (type: string, rest: Record<string, unknown> = {}): RouterStep => ({ do: 'command', command: { type, ...rest } });
const request = (as: string, method: string, params: unknown, timeoutMs?: number): RouterStep => ({ do: 'request', as, method, params, ...(timeoutMs === undefined ? {} : { timeoutMs }) });
const remote = (as: string, params: unknown): RouterStep => request(as, 'remote', params);
const addHost = (sessions?: Array<{ sessionId: string; ptyId: number }>): RouterStep => remote('add', { op: 'addHost', hostId: HOST, connection, ...(sessions ? { sessions } : {}) });
const look: RouterStep = { do: 'look' };
const advance = (ms: number): RouterStep => ({ do: 'advance', ms });
const HELD = [{ sessionId: 's1', ptyId: 4 }, { sessionId: 's2', ptyId: 5 }];
const everyCommand = [
  command('write', { ptyId: 4, data: 'x' }), command('write', { ptyId: 9, data: 'x' }), command('kill', { ptyId: 5 }), command('setActivity', { sessionId: 's1', activity: 'thinking' }), command('setActivity', { sessionId: 's9', activity: 'thinking' }),
  command('resizeBuffer', { sessionId: 's1', cols: 1, rows: 1 }), command('setRendererFocus', { rendererId: 1, sessionIds: ['s1'] }), command('setTapped', { sessionIds: ['s1'] }), command('cliStop', { runId: 1 }), command('removeSession', { sessionId: 's1' }),
  command('setActivity', { sessionId: 's1', activity: 'idle' }), command('write', { ptyId: 4, data: 'late' }), command('removeSession', { sessionId: 's9' }),
];

const routerRuns: Array<[RouterSetting, RouterStep[]]> = [
  [{ children: 2 }, [look, { do: 'port', id: 1 }, ...everyCommand, request('spawn', 'spawn', { sessionId: 'x', ptyId: 1 }), request('peek', 'getOutputPeek', { sessionId: 's1' }), request('ping', 'ping', {}), { do: 'quit' }]],
  [{}, [addHost(HELD), request('peek', 'getOutputPeek', { sessionId: 's1' }, 40), request('drain', 'drainWrites', { ptyId: 5 }, 50), request('here', 'getOutputPeek', { sessionId: 's9' }), request('spawn', 'spawn', { sessionId: 'x', ptyId: 1, hostId: HOST }, 60), command('setActivity', { sessionId: 'x', activity: 'thinking' }), request('spawn here', 'spawn', { sessionId: 'y', ptyId: 2 }), advance(70)]],
  [{}, [request('spawn', 'spawn', { sessionId: 'x', ptyId: 1, hostId: 'nobody' }), remote('ask', { op: 'helper', hostId: 'nobody', method: 'hostInfo', params: {} }), remote('adopt', { op: 'adopt', hostId: 'nobody', sessions: [] }), remote('remove', { op: 'removeHost', hostId: 'nobody' }), remote('forwards', { op: 'listForwards', hostId: 'nobody' })]],
  [{}, [remote('set', { op: 'setForwards', hostId: HOST, ports: [7300, 7301] }), remote('none', { op: 'listForwards', hostId: HOST }), addHost(), remote('list', { op: 'listForwards', hostId: HOST }), remote('set 2', { op: 'setForwards', hostId: HOST, ports: [7301] }), remote('list 2', { op: 'listForwards', hostId: HOST }), remote('remove', { op: 'removeHost', hostId: HOST }), remote('list 3', { op: 'listForwards', hostId: HOST })]],
  // How long a request waits is what it says, or the link's own time.
  [{}, [addHost(), remote('ask', { op: 'helper', hostId: HOST, method: 'hostInfo', params: {}, timeoutMs: 20 }), remote('raw', { op: 'helper', hostId: HOST, method: 'writeFileRaw', params: { path: '/f' }, raw: [104, 105], timeoutMs: 30 }), advance(40)]],
  [{ dialFails: 'ssh: no route to host' }, [addHost(HELD), look, advance(130), addHost(), look, { do: 'quit' }, look, advance(500)]],
];

/** A session that was removed on a host: what still comes for its terminal goes to the host. */
const routerRunsNewer: typeof routerRuns = [
  [{}, [addHost(HELD), look, { do: 'port', id: 1 }, ...everyCommand, look, remote('remove', { op: 'removeHost', hostId: HOST }), look, command('kill', { ptyId: 5 })]],
];

// ---- The forwarded ports, with every request held until a step ends it.

type PlanStep =
  | { do: 'leases'; are: Array<{ port: number; projectId: string }> | null }
  | { do: 'projects'; are: Array<{ id: string; remote?: { hostId: string; path: string } | null }> }
  | { do: 'schedule' | 'resend' | 'sync' }
  | { do: 'resendHost'; host: string }
  | { do: 'hostOf'; project: string }
  | { do: 'status'; host: string }
  | { do: 'answer'; with?: unknown }
  | { do: 'refuse'; message: string }
  | { do: 'advance'; ms: number };

async function runPlan(steps: PlanStep[]): Promise<unknown> {
  mock.timers.enable({ apis: ['setTimeout', 'Date'], now: START_MS });
  const told: unknown[] = [];
  const tell = (key: string, value: unknown): void => { told.push({ at: Date.now() - START_MS, [key]: value }); };
  const requests: Array<{ resolve: (answer: unknown) => void; reject: (error: Error) => void }> = [];
  let leases: Array<{ port: number; projectId: string }> | null = [];
  let projects: Array<{ id: string; remote?: { hostId: string; path: string } | null }> = [];
  const { report } = remoteHostReporter;
  remoteHostReporter.report = ((error: unknown, options: unknown) => { tell('report', [describeError(error), options]); return false; }) as never;
  const plan = new PortForwardPlan({
    leases: () => { if (!leases) throw new Error('the ledger cannot be read'); return leases; },
    projects: () => projects,
    send: (sent: RemoteHostRequest) => { tell('request', sent); return new Promise((resolve, reject) => { requests.push({ resolve, reject }); }); },
    log: (line) => tell('log', line),
  });
  try {
    for (const step of steps) {
      switch (step.do) {
        case 'leases': leases = step.are; break;
        case 'projects': projects = step.are; break;
        case 'schedule': plan.schedule(); break;
        case 'resend': plan.resend(); break;
        case 'resendHost': plan.resendHost(step.host); break;
        case 'sync': void plan.syncNow().then(() => tell('synced', true)); break;
        case 'hostOf': tell('hostOf', plan.hostOfProject(step.project)); break;
        case 'status': void plan.statusOf(step.host).then((status) => tell('status', status)); break;
        case 'answer': requests.shift()?.resolve(step.with); break;
        case 'refuse': requests.shift()?.reject(new Error(step.message)); break;
        case 'advance': for (let passed = 0; passed < step.ms; passed += 1) { mock.timers.tick(1); await settle(); } break;
      }
      await settle();
    }
    return told;
  } finally {
    remoteHostReporter.report = report;
    mock.timers.reset();
  }
}

const onHost = (id: string, hostId: string): { id: string; remote: { hostId: string; path: string } } => ({ id, remote: { hostId, path: '/home/dev/x' } });
const PROJECTS: PlanStep = { do: 'projects', are: [onHost('p1', 'host-one-long'), { id: 'local', remote: null }, { id: 'older' }, onHost('p2', 'host-two-long')] };
const leases = (...pairs: Array<[number, string]>): PlanStep => ({ do: 'leases', are: pairs.map(([port, projectId]) => ({ port, projectId })) });
const sync: PlanStep = { do: 'sync' };
const ok: PlanStep = { do: 'answer', with: { ok: true } };
const planRuns: PlanStep[][] = [
  [PROJECTS, leases([7301, 'p1'], [7300, 'p1'], [7301, 'p1'], [80, 'p1'], [9000, 'local'], [9001, 'older'], [9002, 'gone'], [7400, 'p2']), sync, ok, ok, sync, leases([7301, 'p1']), sync, ok, ok, sync],
  [PROJECTS, leases([1, 'p1']), { do: 'schedule' }, { do: 'schedule' }, { do: 'advance', ms: 99 }, { do: 'schedule' }, { do: 'advance', ms: 1 }, ok, { do: 'schedule' }, { do: 'advance', ms: 100 }],
  // One pass waits for the other, and reads what is wanted when it is its turn.
  [PROJECTS, leases([1, 'p1']), sync, leases([2, 'p1']), sync, sync, ok, ok],
  [PROJECTS, leases([1, 'p1'], [2, 'p2']), sync, { do: 'refuse', message: 'the pty host is restarting' }, ok, sync, ok],
  [PROJECTS, leases([1, 'p1'], [2, 'p2']), sync, ok, ok, { do: 'resend' }, { do: 'advance', ms: 100 }, ok, ok, { do: 'resendHost', host: 'host-two-long' }, { do: 'advance', ms: 100 }, ok, { do: 'resendHost', host: 'nobody' }, { do: 'advance', ms: 100 }],
  [PROJECTS, { do: 'leases', are: null }, sync, leases([1, 'p1']), sync, ok],
  [PROJECTS, { do: 'hostOf', project: 'p1' }, { do: 'hostOf', project: 'local' }, { do: 'hostOf', project: 'older' }, { do: 'hostOf', project: 'gone' }],
  [{ do: 'status', host: 'host-one-long' }, { do: 'answer', with: [{ port: 80, state: 'blocked', detail: 'in use' }, { port: 81, state: 'waiting' }] }, { do: 'status', host: 'host-one-long' }, { do: 'refuse', message: 'no link' }],
];

// ---- A start refused for another terminal of its task.

type SeenSession = {
  id: string; task?: string | null; dead?: boolean; code?: number;
  /** From this time on it has exited, or the host has no record of it. In milliseconds after the start, as all times here. */
  deadFromMs?: number; forgottenFromMs?: number;
};
type LetGo = { killMs: number | null; parked?: boolean };
interface RefusalSetting {
  /** What the host says, look after look. The last stays. `null` is a host that cannot be asked. */
  looks: Array<SeenSession[] | null>;
  /** How long each look takes. */
  lookMs?: number;
  held?: string[];
  running?: string[] | null;
  hangUpFails?: boolean;
  hangUpMs?: number;
  waitMs?: number;
  pollMs?: number;
  /** What the app has let go of, from each time on. */
  letGo?: Array<{ fromMs: number; terminals: Record<string, LetGo> }>;
  /** What the host says once terminals were hung up, how many it then counts, and whether a session uses them by then. */
  looksAfterHangUp?: Array<SeenSession[] | null>;
  hangUpEnds?: number;
  usedAfterHangUp?: boolean;
}

async function settleRefusal(setting: RefusalSetting): Promise<unknown> {
  let now = START_MS;
  let looked = 0;
  let { looks, letGo } = { letGo: [], ...setting };
  const killed = new Map<string, number>();
  const asked: unknown[] = [];
  const lettingGo = {
    letGo: () => {
      const { terminals } = letGo.findLast(({ fromMs }) => now - START_MS >= fromMs) ?? { terminals: {} };
      return new Map(Object.entries(terminals).map(([id, { killMs, parked }]) => [id, { killSentAtMs: killed.get(id) ?? (killMs === null ? null : START_MS + killMs), parked: parked === true }]));
    },
    kill: (hostId: string, sessionId: string) => { asked.push(['kill', hostId, sessionId]); killed.set(sessionId, now); },
    settleGone: (hostId: string, sessionId: string, exitCode: number | null) => { asked.push(['gone', hostId, sessionId, exitCode]); },
  };
  const settler = createLiveSpawnRefusalSettler({
    ...lettingGo,
    snapshot: async (hostId) => {
      asked.push(['snapshot', hostId]);
      now += setting.lookMs ?? 0;
      const seen = looks[Math.min(looked++, looks.length - 1)];
      if (!seen) throw new Error('the link is down');
      const isPast = (time?: number): boolean => time !== undefined && now - START_MS >= time;
      const known = seen.filter(({ forgottenFromMs }) => !isPast(forgottenFromMs));
      return { sessions: known.map(({ id, task, dead, code, deadFromMs }) => ({ sessionId: id, taskId: task === undefined ? 'task-1' : task, projectId: 'project-1', pid: 41, alive: !dead && !isPast(deadFromMs), exitCode: code ?? null, wirePtyId: null, inAltScreen: false })) };
    },
    heldHere: (hostId) => { asked.push(['held', hostId]); return new Set(setting.held ?? []); },
    runningRecordIds: (projectId) => { asked.push(['running', projectId]); if (setting.running === null) throw new Error('not open'); return new Set(setting.running ?? []); },
    hangUp: async (hostId, projectId, sessionIds, keepSessionIds, waitMs) => {
      asked.push(['hangUp', hostId, projectId, [...sessionIds].sort(), [...keepSessionIds].sort(), waitMs]);
      now += setting.hangUpMs ?? 0;
      if (setting.looksAfterHangUp) { looks = setting.looksAfterHangUp; looked = 0; }
      if (setting.usedAfterHangUp) letGo = [];
      if (setting.hangUpFails) throw new Error('still running');
      return setting.hangUpEnds ?? sessionIds.size;
    },
    now: () => now,
    sleep: async (ms) => { now += ms; },
    ...(setting.waitMs === undefined ? {} : { waitMs: setting.waitMs }), ...(setting.pollMs === undefined ? {} : { pollMs: setting.pollMs }),
  });
  const { outcome, ranForMs, liveSessionIds, oldKill } = await settler.settle({ hostId: 'host-1', taskId: 'task-1', projectId: 'project-1', sessionId: 'new' });
  return { outcome, ranForMs, ...(oldKill ? { oldKill } : {}), ...(liveSessionIds ? { liveSessionIds } : {}), cleared: isClearedRefusal(outcome), asked };
}

const ours: SeenSession = { id: 'ours' };
const stray: SeenSession = { id: 'stray' };
const refusals: RefusalSetting[] = [
  { looks: [[]] }, { looks: [[{ id: 'other', task: 'task-2' }, { id: 'none', task: null }, { id: 'new' }, { id: 'done', dead: true }]] }, { looks: [null] },
  { looks: [[stray, { id: 'b' }, { id: 'other', task: 'task-2' }, { id: 'new' }]], running: ['elsewhere'], hangUpMs: 300, waitMs: 1000 }, { looks: [[stray]], lookMs: 400, waitMs: 1000 }, { looks: [[stray]], lookMs: 1400, waitMs: 1000 },
  { looks: [[stray]], running: null }, { looks: [[stray]], running: ['stray'] }, { looks: [[ours, stray]], held: ['ours'], running: ['stray'] }, { looks: [[ours, stray]], held: ['ours'], running: ['ours'], waitMs: 0 }, { looks: [[stray]], hangUpFails: true },
  { looks: [[ours], [ours], []], held: ['ours'] }, { looks: [[ours]], held: ['ours'] }, { looks: [[ours]], held: ['ours'], waitMs: 1000, pollMs: 100 }, { looks: [[ours], null], held: ['ours'] },
  { looks: [[ours, stray], [ours], []], held: ['ours'] }, { looks: [[ours, stray]], held: ['ours'], hangUpMs: 900, waitMs: 1000, pollMs: 100 }, { looks: [[ours, stray], null], held: ['ours'] },
];

/** The terminal this app holds, which it has let go of: its kill was sent that long ago. */
const old = (killMs: number | null, extra: Partial<RefusalSetting> = {}, parked = false): RefusalSetting => ({
  looks: [[ours]], held: ['ours'], letGo: [{ fromMs: 0, terminals: { ours: { killMs, parked } } }], looksAfterHangUp: [[{ id: 'ours', dead: true, code: 129 }]], ...extra,
});
const MINUTE = 60_000;
const letGoRefusals: RefusalSetting[] = [
  // Its time is long over, so it is hung up at once. What its kill was is told in steps.
  old(-60 * MINUTE, { running: ['elsewhere'], hangUpMs: 300 }), ...[-4_999, -5_000, -MINUTE + 1, -MINUTE, -10 * MINUTE + 1, -10 * MINUTE].map((killMs) => old(killMs)), old(1_000),
  // It has its time to exit first, to the millisecond, and may use it.
  old(-100), old(-100, { looks: [[{ ...ours, code: 7, deadFromMs: 1_000 }]] }), old(-1_499, { pollMs: 1 }), old(-100, { waitMs: 1_000 }),
  // Its kill waits behind the exit keys, and is then sent with a time of its own. One that stays parked is never ended.
  old(null, { letGo: [{ fromMs: 0, terminals: { ours: { killMs: null, parked: true } } }, { fromMs: 1_250, terminals: { ours: { killMs: 1_250 } } }] }), old(null, {}, true), old(-MINUTE, {}, true),
  // It never got a kill, so it gets one, and is hung up when that was not enough.
  old(null), old(null, { looks: [[{ ...ours, deadFromMs: 2_000 }]] }), old(null, { waitMs: 1_000 }),
  // It outlives the hangup, goes just then, or the host is gone.
  old(-MINUTE, { hangUpFails: true, looksAfterHangUp: [[ours]] }), old(-MINUTE, { hangUpFails: true }), old(-MINUTE, { hangUpFails: true, looksAfterHangUp: [null] }), old(-MINUTE, { looksAfterHangUp: [[ours]], waitMs: 1_000 }),
  // A record says that it runs, or the records cannot be read.
  old(-MINUTE, { running: ['ours'] }), old(null, { running: ['ours'] }), old(-MINUTE, { running: null }), old(null, { running: null }),
  // The hangup ended none: it goes by itself, or a session uses it again.
  old(-MINUTE, { hangUpEnds: 0, looks: [[{ ...ours, deadFromMs: 750 }]], looksAfterHangUp: undefined }), old(-MINUTE, { hangUpEnds: 0, usedAfterHangUp: true, looksAfterHangUp: undefined }),
  // The host says at the first look that it is gone. Another task's is not told of, nor one it has no record of.
  old(-MINUTE, {
    looks: [[{ id: 'ours', dead: true, code: 129 }, { id: 'other', task: 'task-2', dead: true }, { id: 'nobody', task: null, dead: true }]],
    letGo: [{ fromMs: 0, terminals: { ours: { killMs: -MINUTE }, other: { killMs: -MINUTE }, nobody: { killMs: -MINUTE }, unlisted: { killMs: -MINUTE } } }],
  }),
  // Its record goes between two looks.
  old(-100, { looks: [[{ ...ours, forgottenFromMs: 500 }]] }),
  // Two of them, one later than the other, and one beside a terminal that a session uses.
  old(null, { held: ['a', 'b'], looks: [[{ id: 'a' }, { id: 'b' }]], looksAfterHangUp: [[{ id: 'a', dead: true }, { id: 'b', deadFromMs: 1_750 }]], letGo: [{ fromMs: 0, terminals: { a: { killMs: -MINUTE }, b: { killMs: -500 } } }] }),
  old(-MINUTE, { held: ['ours', 'used'], looks: [[ours, { id: 'used' }]], looksAfterHangUp: [[{ id: 'used' }]] }),
  // One nobody knows, and then the one that was let go of.
  old(-MINUTE, { looks: [[ours, stray], [ours], []], looksAfterHangUp: undefined }),
  // It is let go of while the host answers, so an answer from before says nothing of it.
  old(null, { lookMs: 400, looks: [[{ ...ours, forgottenFromMs: 1_000 }, { id: 'used' }]], held: ['ours', 'used'], letGo: [{ fromMs: 300, terminals: { ours: { killMs: 300 } } }], waitMs: 1_500 }),
  old(null, { lookMs: 400, looks: [[{ id: 'ours', dead: true }]], letGo: [{ fromMs: 300, terminals: { ours: { killMs: 300 } } }] }),
];

/** What the desktop app does since it ends the terminals it has let go of. */
export const routingNewer = {
  'host-router-removed': { call: runRouter, inputs: routerRunsNewer },
  'settle-let-go': { call: settleRefusal, inputs: letGoRefusals.map((setting) => [setting]) },
};

export const routing = {
  'host-router': { call: runRouter, inputs: routerRuns },
  'port-forward-plan': { call: runPlan, inputs: planRuns.map((steps) => [steps]) },
  'settle-live-refusal': { call: settleRefusal, inputs: refusals.map((setting) => [setting]) },
  'sibling-host-removal': {
    call: (id: string, held: string[], live: string[] | null) => [siblingHostRemoval(id, new Set(held), live ?? undefined), unsettledRefusal()],
    inputs: [['a', ['a'], []], ['a', ['a'], null], ['a', ['a'], ['a']], ['a', [], null], ['a', [], ['a']], ['a', ['b'], ['c']], ['a', [], []]],
  },
};