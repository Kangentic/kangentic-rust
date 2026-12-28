import { mock } from 'node:test';
import { createProgramUpdater, programUpdateReportTags, type HeldRemoteSession, type LinkState } from '../../../../../src/main/remote/program-update';
import type { HostCommandRequest } from '../../../../../src/main/remote/protocol/messages';
import { answersInTurn, describeError, settle, sumOf, type AnswerStep } from './host-access';

// ---- The update of a host's program, step by step.

type Method = 'programInfo' | 'snapshot' | 'runCommand' | 'retire' | 'draft' | 'suspend' | 'endShell' | 'resume' | 'startAgain';
interface FakeSession {
  id: string;
  host?: string;
  kind?: HeldRemoteSession['kind'];
  project?: string;
  pid?: number;
  alive?: boolean;
  /** Whether it is between turns, or what the look fails with. */
  safe?: boolean | string;
  draft?: boolean;
  restart?: 'restart' | 'unused' | 'unresumable';
}
type UpdateStep = { together?: boolean } & (
  | AnswerStep<Method>
  /** Adds a session, or changes what is named of one. */
  | ({ do: 'session' } & FakeSession)
  | { do: 'host'; version?: string | null; pid?: number; unheld?: number; retires?: boolean; starting?: boolean }
  | { do: 'change' | 'dispose' }
  | { do: 'link'; state: LinkState; host?: string }
  | { do: 'consider' | 'forget'; host?: string }
  | { do: 'advance'; ms: number }
);

const START_MS = 1_000_000;
const TICK_MS = 250;
const HOST = 'host-1-of-two';
const APP = '0.65.0';

async function runUpdate(appVersion: string | null, steps: UpdateStep[]): Promise<unknown> {
  mock.timers.enable({ apis: ['setTimeout', 'Date'], now: START_MS });
  const calls: unknown[] = [];
  let considered = 0;
  const host = { version: '0.62.0' as string | null, pid: 4000, unheld: 0, retires: false, starting: false };
  const sessions = new Map<string, Required<FakeSession>>();
  const listeners = new Set<() => void>();
  const turns = answersInTurn<Method>();
  const liveOn = (hostId: string): Required<FakeSession>[] => [...sessions.values()].filter((session) => session.alive && session.host === hostId);
  const isSafe = ({ sessionId }: HeldRemoteSession): boolean => {
    const { safe } = sessions.get(sessionId)!;
    if (typeof safe === 'string') throw new Error(safe);
    return safe;
  };
  const record = (sessionId: string, pid: number, alive: boolean): object => ({ sessionId, taskId: null, projectId: 'project-1', pid, alive, exitCode: null, wirePtyId: null, inAltScreen: false });
  const runScript = ({ args }: HostCommandRequest): object => {
    const stdout = { 'kangentic-list': args.slice(3).map((pid) => String(Number(pid) + 100)).join('\n'), 'kangentic-wait': '0\n', 'kangentic-stop': 'kangentic-stop:scheduled\n' }[args[2]];
    return { code: 0, stdout, stderr: '', timedOut: false };
  };
  const updater = createProgramUpdater({
    appVersion: () => appVersion ?? undefined,
    programInfo: (hostId) => { calls.push(['info', hostId]); return turns.ask('programInfo', () => ({ version: host.version, startedAt: '', liveSessions: liveOn(hostId).length + host.unheld, installedVersions: [] })); },
    snapshot: (hostId) => { calls.push(['snapshot', hostId]); return turns.ask('snapshot', () => ({ ownerEpoch: 1, daemonPid: host.pid, daemonStartedAt: '', sessions: [...[...sessions.values()].filter((session) => session.host === hostId).map(({ id, pid, alive }) => record(id, pid, alive)), ...Array.from({ length: host.unheld }, (_, index) => record(`unheld-${index}`, 9000 + index, true))] })); },
    runCommand: (hostId, request) => { calls.push(['run', hostId, request.file, sumOf(request.args[1]), request.args.slice(2), request.timeoutMs]); return turns.ask('runCommand', () => runScript(request)); },
    supports: (_hostId, method) => method === 'retireIfIdle' && host.retires,
    retireIfIdle: (hostId, pid) => { calls.push(['retire', hostId, pid]); return turns.ask('retire', () => ({ retired: true, liveSessions: 0 })); },
    liveRemotePtys: (hostId) => liveOn(hostId).map(({ id }, index) => ({ sessionId: id, ptyId: index + 1 })),
    heldSessions: (hostId) => liveOn(hostId).map(({ id, kind, project }) => ({ sessionId: id, taskId: kind === 'task' ? `task-${id}` : null, projectId: project, kind })),
    isAtSafePoint: isSafe,
    hasStartInFlight: () => host.starting,
    hasFreshDraft: (sessionId) => turns.ask('draft', () => sessions.get(sessionId)!.draft),
    suspendTask: async (held, stillEligible) => {
      calls.push(['suspend', held.sessionId, held.taskId]);
      return turns.ask('suspend', () => {
        const session = sessions.get(held.sessionId)!;
        if (!session.alive) return 'not-live';
        if (!stillEligible()) return 'declined';
        session.alive = false;
        return 'paused';
      });
    },
    terminalRestartability: ({ sessionId }) => sessions.get(sessionId)!.restart,
    endUnusedTerminal: ({ sessionId }) => { calls.push(['end unused', sessionId]); sessions.get(sessionId)!.alive = false; },
    endShell: ({ sessionId }) => { calls.push(['end shell', sessionId]); return turns.ask('endShell', () => { sessions.get(sessionId)!.alive = false; return null; }); },
    endTerminal: (held, stillEligible) => {
      calls.push(['end terminal', held.sessionId]);
      const session = sessions.get(held.sessionId)!;
      if (!session.alive) return 'failed';
      if (!stillEligible()) return 'deferred';
      session.alive = false;
      return { startAgain: () => { calls.push(['start again', held.sessionId]); return turns.ask('startAgain', () => null); }, giveUp: () => { calls.push(['give up', held.sessionId]); } };
    },
    resumeTasks: (byProject) => { calls.push(['resume', [...byProject].map(([project, ids]) => [project, [...ids]])]); return turns.ask('resume', () => null); },
    holdStarts: (hostId) => { calls.push(['hold', hostId]); return () => { calls.push(['release', hostId]); }; },
    onSessionChange: (listener) => { calls.push('listen'); listeners.add(listener); return () => { calls.push('stop listening'); listeners.delete(listener); }; },
    stageReporter: { report: (error, stage, ranForMs) => { calls.push({ report: [describeError(error), programUpdateReportTags(stage, ranForMs)] }); } },
    log: (line) => { calls.push({ log: line }); },
  });
  try {
    /** An error nobody catches goes up into the event or the timer that asked. */
    const uncaught = (run: () => void): void => {
      try { run(); } catch (error) { calls.push({ uncaught: (error as Error).message }); }
    };
    for (const step of steps) {
      switch (step.do) {
        case 'answer': case 'hold': case 'unhold': case 'free': turns.take(step); break;
        case 'session': {
          const { do: _do, together: _together, ...named } = step;
          const usual = { host: HOST, kind: 'task' as const, project: 'project-1', pid: 5000 + sessions.size, alive: true, safe: true, draft: false, restart: 'restart' as const };
          sessions.set(step.id, { ...usual, ...sessions.get(step.id), ...named });
          break;
        }
        case 'host': {
          const { do: _do, together: _together, ...named } = step;
          Object.assign(host, named);
          break;
        }
        case 'change': for (const listener of [...listeners]) listener(); break;
        case 'link': uncaught(() => updater.onLinkState(step.host ?? HOST, step.state)); break;
        case 'consider': void updater.consider(step.host ?? HOST).then(() => { considered += 1; }); break;
        case 'forget': updater.forgetHost(step.host ?? HOST); break;
        case 'dispose': updater.dispose(); break;
        case 'advance':
          for (let ms = 0; ms < step.ms; ms += TICK_MS) {
            uncaught(() => mock.timers.tick(TICK_MS));
            await settle();
          }
          break;
      }
      if (!step.together) await settle();
    }
    return { considered, calls };
  } finally {
    updater.dispose();
    mock.timers.reset();
  }
}

const up: UpdateStep = { do: 'link', state: 'connected' };
const down: UpdateStep = { do: 'link', state: 'reconnecting' };
const consider: UpdateStep = { do: 'consider' };
const change: UpdateStep = { do: 'change' };
const dispose: UpdateStep = { do: 'dispose' };
const forget: UpdateStep = { do: 'forget' };
const free: UpdateStep = { do: 'free' };
const advance = (ms: number): UpdateStep => ({ do: 'advance', ms });
const session = (id: string, more: Omit<FakeSession, 'id'> = {}): UpdateStep => ({ do: 'session', id, ...more });
const terminal = (id: string, more: Omit<FakeSession, 'id'> = {}): UpdateStep => session(id, { kind: 'command-terminal', ...more });
const host = (named: Omit<Extract<UpdateStep, { do: 'host' }>, 'do' | 'together'>): UpdateStep => ({ do: 'host', ...named });
const hold = (method: Method): UpdateStep => ({ do: 'hold', method });
const unhold = (method: Method): UpdateStep => ({ do: 'unhold', method });
const throwing = (method: Method, throws: string): UpdateStep => ({ do: 'answer', method, throws });
const answered = (method: Method, value: unknown): UpdateStep => ({ do: 'answer', method, value });
const script = (code: number | null, stdout: string): UpdateStep => answered('runCommand', { code, stdout, stderr: '', timedOut: false });
const together = (step: UpdateStep): UpdateStep => ({ ...step, together: true });
/** The old program ends and the new one answers. */
const swapped: UpdateStep[] = [down, host({ version: APP, pid: 4001 }), up];
/** A swap whose link stays away. */
const neverBack: UpdateStep[] = [up, terminal('terminal'), session('a'), consider, advance(2_000), down, advance(60_000)];

const UPDATES: Array<[appVersion: string | null, steps: UpdateStep[]]> = [
  // Which programs go.
  ...[
    [up, consider, ...swapped, advance(1_000)],
    ...['0.66.0', APP, null, '0.65'].map((version) => [up, host({ version }), consider, consider]),
    [up, throwing('programInfo', 'no answer'), consider, throwing('snapshot', 'no list'), consider, consider, ...swapped],
    [up, host({ unheld: 1 }), consider, host({ unheld: 0 }), consider, ...swapped],
    [up, session('a'), consider, host({ unheld: 1 }), advance(2_000), host({ unheld: 0 }), consider, advance(2_000), ...swapped],
    [up, host({ retires: true }), consider, ...swapped],
    [up, host({ retires: true }), answered('retire', { retired: false, liveSessions: 2 }), session('a'), consider, advance(2_000)],
    [up, host({ retires: true }), throwing('retire', 'no answer'), consider],
    [up, host({ version: '0.64.0' }), hold('programInfo'), consider, dispose, free, consider],
    [up, hold('snapshot'), consider, consider, free, free, ...swapped],
    [consider, up],
    [up, together(consider), consider, ...swapped],
    // The wait for every agent to be between turns.
    [up, session('a'), session('b', { safe: false, project: 'project-2' }), consider, advance(3_000), session('b', { safe: true }), change, advance(1_750), advance(250), ...swapped, advance(250), consider],
    [up, session('a'), consider, advance(1_000), session('a', { safe: false }), change, advance(2_000), session('a', { safe: true }), together(change), change, advance(1_000), change, advance(1_000), ...swapped],
    [up, session('a'), consider, advance(1_000), session('a', { safe: false }), advance(2_000), session('a', { safe: true }), advance(2_000), change, advance(2_000), ...swapped],
    [up, session('a'), session('b', { draft: true }), consider, advance(2_000), session('b', { draft: false }), change, advance(2_000), ...swapped],
    [up, session('a'), throwing('draft', 'no screen'), consider, advance(2_000)],
    [up, session('a'), session('b'), hold('suspend'), consider, advance(2_000), free, session('b', { safe: false }), free, advance(2_000), unhold('suspend'), session('a', { alive: true }), session('b', { safe: true }), change, advance(2_000), ...swapped],
    [up, session('a'), session('b'), hold('suspend'), hold('resume'), consider, advance(2_000), free, session('b', { safe: false }), free, session('b', { safe: 'no look' }), free, free],
    [up, session('a'), host({ starting: true }), consider, advance(3_000), host({ starting: false }), change, advance(1_000), host({ starting: true }), advance(1_000), host({ starting: false }), change, advance(2_000), ...swapped],
    [up, session('a'), hold('programInfo'), consider, free, advance(2_000), host({ starting: true }), free],
    [up, session('a'), consider, down, advance(3_000), up, advance(2_000), ...swapped],
    // Each kind of session.
    [up, terminal('terminal'), session('a'), consider, advance(2_000), ...swapped],
    [up, session('a'), terminal('unused', { restart: 'unused' }), session('b'), consider, advance(2_000), ...swapped],
    [up, session('a'), session('shell', { kind: 'shell' }), consider, advance(2_000), ...swapped],
    [up, session('shell', { kind: 'shell' }), throwing('endShell', 'no end'), consider, advance(2_000)],
    [up, session('a'), terminal('terminal', { restart: 'unresumable' }), consider, advance(3_000), session('terminal', { alive: false }), change, advance(2_000), ...swapped],
    [up, session('a'), session('workflow', { kind: 'workflow' }), consider, advance(3_000), session('workflow', { alive: false }), change, advance(2_000), ...swapped],
    [up, session('a'), terminal('terminal'), hold('suspend'), consider, advance(2_000), session('terminal', { alive: false }), free],
    [up, session('a'), terminal('terminal'), hold('suspend'), consider, advance(2_000), session('terminal', { safe: false }), free],
    [up, terminal('first'), terminal('second'), session('a'), hold('suspend'), consider, advance(2_000), down, session('a', { safe: false }), free, session('a', { safe: true }), up, advance(1_000)],
    [up, session('a'), hold('suspend'), consider, advance(2_000), session('a', { alive: false }), free, ...swapped],
    [up, session('a'), throwing('suspend', 'no pause'), consider, advance(2_000)],
    [up, session('a', { pid: 0 }), session('b', { pid: 1 }), consider, advance(2_000), ...swapped],
    // The agents under the shells.
    [up, session('a'), script(1, ''), consider, advance(2_000), advance(2_750), advance(250), ...swapped],
    [up, session('a'), throwing('runCommand', 'no list'), consider, advance(5_000), ...swapped],
    [up, session('a'), script(0, ' 5100\n1 0 x 5.5\n-3\t5101  '), throwing('runCommand', 'no wait'), consider, advance(5_000), ...swapped],
    [up, session('a'), script(0, '\n'), consider, advance(2_000), ...swapped],
    ...['2\n', '0', 'x', '', '-1'].map((left) => [up, session('a'), script(0, '5100'), script(0, left), consider, advance(2_000)]),
    // Something still runs.
    [up, session('a'), hold('suspend'), consider, advance(2_000), host({ unheld: 1 }), free, advance(9_750), advance(250)],
    [up, session('a'), hold('suspend'), consider, advance(2_000), host({ unheld: 1 }), free, advance(1_000), host({ unheld: 0 }), advance(250), ...swapped],
    [up, session('a'), hold('suspend'), consider, advance(2_000), throwing('programInfo', 'no answer'), free, advance(250), ...swapped],
    [up, session('a'), hold('runCommand'), consider, advance(2_000), free, host({ unheld: 1 }), free],
    // The stop.
    ...[[5, 'kangentic-stop:not-the-program\n'], [0, 'done\n'], [0, ''], [3, 'a b\tkangentic-stop:bad-pid \n'], [null, 'kangentic-stop:scheduled\n']].map(([code, stdout]) => [up, session('a'), script(0, ''), script(code as number | null, stdout as string), consider, advance(2_000), consider, up]),
    [up, throwing('runCommand', 'no answer'), consider],
    ...[1, 0, -4, 2 ** 53].map((pid) => [up, host({ pid }), consider]),
    ...['0.62.0/../../x', '0.62.0 x', '0.62.0\n'].map((version) => [up, host({ version }), consider]),
    [up, session('a'), consider, advance(2_000), advance(14_750), advance(250)],
    neverBack,
    [...neverBack, up, advance(1_000), up],
    [...neverBack, down, forget, up],
    [...neverBack, dispose, up],
    [up, consider, down, host({ version: '0.63.0', pid: 4001 }), up],
    [up, consider, down, host({ version: APP }), up],
    [up, consider, up],
    [up, consider, down, throwing('programInfo', 'no answer'), up],
    [up, consider, { do: 'link', state: 'stopped' }, { do: 'link', state: 'connecting' }, host({ version: APP, pid: 4001 }), up],
    // Bringing the agents back.
    [up, session('a'), terminal('first'), terminal('second'), throwing('resume', 'no resume'), throwing('startAgain', 'no start'), consider, advance(2_000), ...swapped],
    [up, session('a'), hold('resume'), consider, advance(2_000), ...swapped, advance(7_000), { do: 'answer', method: 'resume', throws: 'late' }, free],
    // A look that fails.
    [up, session('a', { safe: 'no look' }), consider, session('a', { safe: true }), change, advance(2_000), ...swapped],
    [up, session('a'), hold('programInfo'), consider, free, advance(2_000), session('a', { safe: 'no look' }), free],
    [up, session('a'), consider, throwing('programInfo', 'no answer'), advance(2_000), ...swapped],
    // A host that goes, and an app that quits.
    [up, session('a'), consider, advance(1_000), forget, advance(2_000), change, consider, advance(2_000), ...swapped],
    [up, session('a'), host({ retires: true }), hold('suspend'), consider, advance(2_000), forget, free],
    [up, session('a'), hold('programInfo'), consider, free, advance(2_000), forget, free],
    [up, terminal('terminal'), consider, advance(2_000), dispose],
    [up, terminal('terminal'), session('a'), hold('suspend'), consider, advance(2_000), down, forget, free],
    [up, session('a'), consider, dispose, advance(3_000), consider, change],
    [forget, dispose, consider, up],
    // Two hosts at once.
    [up, { do: 'link', state: 'connected', host: 'host-2' }, session('a'), session('b', { host: 'host-2', safe: false }), consider, { do: 'consider', host: 'host-2' }, advance(2_000), ...swapped, host({ version: '0.62.0' }), session('b', { safe: true }), change, advance(2_000), { do: 'link', state: 'reconnecting', host: 'host-2' }, host({ version: APP, pid: 4002 }), { do: 'link', state: 'connected', host: 'host-2' }],
  ].map((steps): [string, UpdateStep[]] => [APP, steps as UpdateStep[]]),
  [null, [up, consider]],
  ['', [up, consider]],
  // An app version that changes nothing about the host's words.
  ['0.65.0-beta.1', [up, consider, down, host({ version: '0.65.0-beta.1', pid: 4001 }), up]],
];

/** Runs whose look fails in an event or a timer, where the original catches nothing. */
const UNCAUGHT: Array<[appVersion: string, steps: UpdateStep[]]> = [
  [APP, [up, session('a'), consider, down, advance(1_000), session('a', { safe: 'no look' }), up]],
  [APP, [up, session('a'), consider, session('a', { safe: 'no look' }), advance(2_000)]],
];

export const programUpdate = {
  'program-update-uncaught': { call: runUpdate, inputs: UNCAUGHT },
  'program-update': { call: runUpdate, inputs: UPDATES },
};
