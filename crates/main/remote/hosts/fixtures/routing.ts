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
  [{}, [addHost(HELD), look, { do: 'port', id: 1 }, ...everyCommand, look, remote('remove', { op: 'removeHost', hostId: HOST }), look, command('kill', { ptyId: 5 })]],
  [{}, [addHost(HELD), request('peek', 'getOutputPeek', { sessionId: 's1' }, 40), request('drain', 'drainWrites', { ptyId: 5 }, 50), request('here', 'getOutputPeek', { sessionId: 's9' }), request('spawn', 'spawn', { sessionId: 'x', ptyId: 1, hostId: HOST }, 60), command('setActivity', { sessionId: 'x', activity: 'thinking' }), request('spawn here', 'spawn', { sessionId: 'y', ptyId: 2 }), advance(70)]],
  [{}, [request('spawn', 'spawn', { sessionId: 'x', ptyId: 1, hostId: 'nobody' }), remote('ask', { op: 'helper', hostId: 'nobody', method: 'hostInfo', params: {} }), remote('adopt', { op: 'adopt', hostId: 'nobody', sessions: [] }), remote('remove', { op: 'removeHost', hostId: 'nobody' }), remote('forwards', { op: 'listForwards', hostId: 'nobody' })]],
  [{}, [remote('set', { op: 'setForwards', hostId: HOST, ports: [7300, 7301] }), remote('none', { op: 'listForwards', hostId: HOST }), addHost(), remote('list', { op: 'listForwards', hostId: HOST }), remote('set 2', { op: 'setForwards', hostId: HOST, ports: [7301] }), remote('list 2', { op: 'listForwards', hostId: HOST }), remote('remove', { op: 'removeHost', hostId: HOST }), remote('list 3', { op: 'listForwards', hostId: HOST })]],
  // How long a request waits is what it says, or the link's own time.
  [{}, [addHost(), remote('ask', { op: 'helper', hostId: HOST, method: 'hostInfo', params: {}, timeoutMs: 20 }), remote('raw', { op: 'helper', hostId: HOST, method: 'writeFileRaw', params: { path: '/f' }, raw: [104, 105], timeoutMs: 30 }), advance(40)]],
  [{ dialFails: 'ssh: no route to host' }, [addHost(HELD), look, advance(130), addHost(), look, { do: 'quit' }, look, advance(500)]],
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

type SeenSession = { id: string; task?: string | null; dead?: boolean };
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
}

async function settleRefusal(setting: RefusalSetting): Promise<unknown> {
  let now = START_MS;
  let looked = 0;
  const asked: unknown[] = [];
  const settler = createLiveSpawnRefusalSettler({
    snapshot: async (hostId) => {
      asked.push(['snapshot', hostId]);
      now += setting.lookMs ?? 0;
      const seen = setting.looks[Math.min(looked++, setting.looks.length - 1)];
      if (!seen) throw new Error('the link is down');
      return { sessions: seen.map(({ id, task, dead }) => ({ sessionId: id, taskId: task === undefined ? 'task-1' : task, projectId: 'project-1', pid: 41, alive: !dead, exitCode: null, wirePtyId: null, inAltScreen: false })) };
    },
    heldHere: (hostId) => { asked.push(['held', hostId]); return new Set(setting.held ?? []); },
    runningRecordIds: (projectId) => { asked.push(['running', projectId]); if (setting.running === null) throw new Error('not open'); return new Set(setting.running ?? []); },
    hangUp: async (hostId, projectId, sessionIds, keepSessionIds, waitMs) => {
      asked.push(['hangUp', hostId, projectId, [...sessionIds].sort(), [...keepSessionIds].sort(), waitMs]);
      now += setting.hangUpMs ?? 0;
      if (setting.hangUpFails) throw new Error('still running');
      return sessionIds.size;
    },
    now: () => now,
    sleep: async (ms) => { now += ms; },
    ...(setting.waitMs === undefined ? {} : { waitMs: setting.waitMs }), ...(setting.pollMs === undefined ? {} : { pollMs: setting.pollMs }),
  });
  const { outcome, ranForMs, liveSessionIds } = await settler.settle({ hostId: 'host-1', taskId: 'task-1', projectId: 'project-1', sessionId: 'new' });
  return { outcome, ranForMs, ...(liveSessionIds ? { liveSessionIds } : {}), cleared: isClearedRefusal(outcome), asked };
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

export const routing = {
  'host-router': { call: runRouter, inputs: routerRuns },
  'port-forward-plan': { call: runPlan, inputs: planRuns.map((steps) => [steps]) },
  'settle-live-refusal': { call: settleRefusal, inputs: refusals.map((setting) => [setting]) },
  'sibling-host-removal': {
    call: (id: string, held: string[], live: string[] | null) => [siblingHostRemoval(id, new Set(held), live ?? undefined), unsettledRefusal()],
    inputs: [['a', ['a'], []], ['a', ['a'], null], ['a', ['a'], ['a']], ['a', [], null], ['a', [], ['a']], ['a', ['b'], ['c']], ['a', [], []]],
  },
};