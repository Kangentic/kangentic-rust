import { EventEmitter } from 'node:events';
import os from 'node:os';
import { mock } from 'node:test';
import { listAgentsOnHost, resetAgentListForTests } from '../../../../../src/main/agent/agent-list';
import { PATHS } from '../../../../../src/main/config/paths';
import { devPortRepository } from '../../../../../src/main/db/repositories/dev-port-repository';
import { SshHostRepository } from '../../../../../src/main/db/repositories/ssh-host-repository';
import { remoteGitRunnerFor, setRemoteGitResolver } from '../../../../../src/main/git/remote-git';
import { remoteWorktreeBackendFor, setRemoteWorktreeResolver } from '../../../../../src/main/git/remote-worktree';
import { setRemoteProjectLookup } from '../../../../../src/main/remote/host-paths';
import { hostAccessFor, setHostAccessLookup } from '../../../../../src/main/remote/host-transfer';
import type { HostAsset, HostInstallErrorCode, HostInstallStep } from '../../../../../src/main/remote/link/host-installer';
import { setPortForwardPlan } from '../../../../../src/main/remote/port-forward-plan';
import { programUpdateReportTags, type HeldRemoteSession, type LinkState } from '../../../../../src/main/remote/program-update';
import type { HelperMethod, HostCommandRequest, RemoteHostRequest } from '../../../../../src/main/remote/protocol/messages';
import { setRemoteTeamFileHost } from '../../../../../src/main/remote/remote-board-config';
import { createRemoteHosting } from '../../../../../src/main/remote/remote-hosting';
import { resolveRemoteLaunch, setRemoteLaunchResolver } from '../../../../../src/main/remote/remote-launch';
import { remoteHostReporter, remoteProgramUpdateReporter } from '../../../../../src/main/remote/remote-report';
import type { DevPortLease, Project, SshHost } from '../../../../../src/shared/types';
import { answersInTurn, describeError, outcomeOf, settle, type AnswerStep } from './host-access';
import { onEach, place, platformNow, type Platform } from './sign-in';

// ---- Everything about hosts, put together: what a link's report and a connect bring about, step by step.

/** Why an install fails. */
interface InstallFails { name?: string; message: string; code?: HostInstallErrorCode; step?: HostInstallStep; exitCode?: number | null; hostArch?: string | null }
type Method = 'install' | 'firstConnected' | 'endTerminal' | 'draft' | HelperMethod | RemoteHostRequest['op'];
interface HostedProject { id: string; path: string; host?: string; folder?: string; hidden?: boolean }
interface HostingSetting {
  hosts?: Array<Partial<SshHost>>;
  /** The version of this app's program, and `null` for a build without one. */
  asset?: string | null;
  /** What the look for the program finds wrong. Only an app newer than 0.74.0 tells it. */
  problem?: string;
  mayArrive?: boolean;
  updates?: boolean;
  projects?: HostedProject[];
  leases?: Array<[port: number, project: string]>;
}
type HostingStep = { together?: boolean } & (
  | AnswerStep<Method>
  | { do: 'connect' | 'disconnect' | 'expectFirst' | 'holdStarts' | 'consider' | 'supports'; host?: string }
  | { do: 'connectAll' | 'releaseStarts' | 'restarted' | 'change' }
  | { do: 'link'; state: LinkState; detail?: string; host?: string }
  /** Changes a host's row, or with `gone` takes it away. */
  | { do: 'row'; host?: string; gone?: boolean; removedAt?: string }
  | { do: 'rowsFail'; message: string }
  | { do: 'leases'; leases: Array<[port: number, project: string]> }
  /** What the next look for this app's program finds. */
  | { do: 'asset'; version: string | null; problem?: string }
  /** Another program answers on the host. */
  | { do: 'program'; version: string }
  | { do: 'terminal'; alive?: boolean; safe?: boolean }
  | { do: 'whose'; path: string }
  | { do: 'launch'; path: string; removes?: boolean }
  | { do: 'probe'; cli: string }
  | { do: 'advance'; ms: number }
);

const START_MS = 1_000_000;
const TICK_MS = 250;
const HOST = 'host-1-of-two';
const APP = '1.0.0';

const usualScript = ({ file, args }: HostCommandRequest): object => {
  const stdout = file === 'sh' ? { 'kangentic-list': '4100\n', 'kangentic-wait': '0\n', 'kangentic-stop': 'kangentic-stop:scheduled\n' }[args[2]] : '2.1.0 (Agent)\n';
  return { code: 0, stdout, stderr: '', timedOut: false };
};

async function runHosting(setting: HostingSetting, steps: HostingStep[]): Promise<unknown> {
  const { configDir } = PATHS;
  const { hostname } = os;
  const { list, getById } = SshHostRepository.prototype;
  const { listAll, onChange } = devPortRepository;
  const reports = [remoteHostReporter.report, remoteProgramUpdateReporter.report] as const;
  mock.timers.enable({ apis: ['setTimeout', 'Date'], now: START_MS });
  const calls: unknown[] = [];
  const tell = (...call: unknown[]): void => { calls.push([Date.now() - START_MS, ...call]); };
  const rows = new Map((setting.hosts ?? [{}]).map((host) => {
    const row = { id: HOST, name: 'Lab', destination: 'dev@lab', key_path: null, key_created: false, created_at: '', removed_at: null, reveal_pending: false, ...host };
    return [row.id, row as SshHost];
  }));
  let rowsFail: string | null = null;
  let leases = setting.leases ?? [];
  let found = { version: setting.asset === undefined ? APP : setting.asset, problem: setting.problem };
  let leasesChanged = (): void => undefined;
  let version = APP;
  let daemonPid = 4000;
  const terminal = { alive: false, safe: true };
  const releases: Array<() => void> = [];
  const turns = answersInTurn<Method>();
  const sessions = (hostId: string): string[] => (terminal.alive && hostId === HOST ? ['terminal-1'] : []);
  const readRows = <Value>(read: () => Value): Value => {
    if (rowsFail) throw new Error(rowsFail);
    return read();
  };

  PATHS.configDir = place(platformNow(), 'config');
  os.hostname = () => 'a test computer';
  SshHostRepository.prototype.list = () => readRows(() => [...rows.values()].filter((row) => !row.removed_at));
  SshHostRepository.prototype.getById = (id) => readRows(() => rows.get(id));
  devPortRepository.listAll = () => leases.map(([port, projectId]) => ({ port, projectId, taskId: 'task-1' }) as unknown as DevPortLease);
  devPortRepository.onChange = (listener) => { leasesChanged = listener; return () => undefined; };
  remoteHostReporter.report = (error, options) => { tell('report', describeError(error), options); return false; };
  remoteProgramUpdateReporter.report = (error, options) => { tell('report', describeError(error), options); return false; };

  const usual = (request: RemoteHostRequest): unknown => {
    if (request.op !== 'helper') return null;
    switch (request.method) {
      case 'hostInfo': return { home: '/home/dev', shellPath: '/bin/bash', shellName: 'bash' };
      case 'programInfo': return { version, startedAt: '', liveSessions: sessions(request.hostId).length, installedVersions: [] };
      case 'pruneVersions': return { removed: [] };
      case 'snapshot': return { ownerEpoch: 1, daemonPid, daemonStartedAt: '', sessions: sessions(request.hostId).map((sessionId) => ({ sessionId, taskId: null, projectId: 'project-1', pid: 4100, alive: true, exitCode: null, wirePtyId: null, inAltScreen: false })) };
      case 'runCommand': return usualScript(request.params as HostCommandRequest);
      case 'removeFiles': return { removed: 1 };
      default: throw new Error(`no answer to ${request.method}`);
    }
  };
  const sessionManager = Object.assign(new EventEmitter(), {
    setRemoteSessionRelay: () => undefined,
    setLiveSpawnRefusalSettler: () => undefined,
    remoteHostRequest: (request: RemoteHostRequest) => {
      const isScript = request.op === 'helper' && request.method === 'runCommand' && (request.params as HostCommandRequest).file === 'sh';
      tell('request', isScript ? { script: (request.params as HostCommandRequest).args[2] } : request);
      return turns.ask(request.op === 'helper' ? request.method : request.op, () => usual(request));
    },
    liveRemotePtys: (hostId: string) => sessions(hostId).map((sessionId) => ({ sessionId, ptyId: 7 })),
  });
  const projects = (setting.projects ?? []).map((project) => ({ ...project, remote: project.host ? { hostId: project.host, path: project.folder ?? '/home/dev/app' } : null }) as unknown as Project & HostedProject);
  const hosting = createRemoteHosting({
    sessionManager: sessionManager as never,
    projects: () => ({ list: () => projects.filter((project) => !project.hidden), listIncludingHidden: () => projects }),
    hostAsset: () => {
      const assets = found.version === null ? null : [{ version: found.version, sha256: 'a', arch: 'x64', filePath: '/x' } as HostAsset];
      return found.problem ? { assets: assets ?? [], problemKind: found.problem } as never : assets;
    },
    ...(setting.mayArrive ? { programMayArrive: true } : {}),
    sshPath: 'ssh',
    onHostsChanged: (hostId) => { const { state, detail, since } = hosting.status.get(hostId)!; tell('status', hostId, { state, detail, since }); },
    onHostFirstConnected: (hostId) => { tell('first connected', hostId); return turns.ask('firstConnected', () => undefined); },
    onHostReconnected: (hostId) => { tell('reconnected', hostId); },
    ...(setting.updates ? {
      programUpdateSessions: {
        heldSessions: (hostId) => sessions(hostId).map((sessionId): HeldRemoteSession => ({ sessionId, taskId: null, projectId: 'project-1', kind: 'command-terminal' })),
        isAtSafePoint: () => { tell('safe?'); return terminal.safe; },
        hasStartInFlight: () => false,
        hasFreshDraft: () => turns.ask('draft', () => false),
        suspendTask: () => { throw new Error('no task runs'); },
        terminalRestartability: () => 'restart',
        endTerminal: () => {
          tell('end terminal');
          terminal.alive = false;
          return { startAgain: async () => { tell('start again'); }, giveUp: () => { tell('give up'); } };
        },
        endUnusedTerminal: () => undefined,
        endShell: async () => undefined,
        resumeTasks: async () => { tell('resume'); },
      },
    } : {}),
    log: (line) => { tell('log', line); },
  });
  const parts = (hosting.hostService as unknown as { deps: Record<string, unknown> }).deps;
  parts.createRunner = (config: { args: string[] }) => config;
  parts.install = async (run: { args: string[] }) => {
    tell('install', run.args);
    const { fails, ...installed } = await turns.ask('install', () => ({ directory: '/home/dev/.kangentic', relayCommand: 'relay', installed: true })) as { fails?: InstallFails };
    if (!fails) return installed;
    const { message, ...members } = fails;
    throw Object.assign(new Error(message), members);
  };
  parts.captureKeyPrompt = async (args: string[]) => { tell('prompt', args); return null; };

  /** Whether the agents found on a host are looked for again. A look keeps its answer until then. */
  const lookForAgents = async (hostId: string): Promise<boolean> => {
    let asked = false;
    await listAgentsOnHost(hostId, async () => { asked = true; return { status: 'found', version: '1', detail: null } as never; });
    return asked;
  };
  try {
    for (const row of rows.keys()) await lookForAgents(row);
    for (const step of steps) {
      const host = 'host' in step && step.host ? step.host : HOST;
      switch (step.do) {
        case 'answer': case 'hold': case 'unhold': case 'free': turns.take(step); break;
        case 'connect': void hosting.connectHost(host).then(() => tell('tried', host)); break;
        case 'connectAll': void outcomeOf(hosting.connectAll()).then((outcome) => tell('tried all', outcome)); break;
        case 'disconnect': void hosting.hostService.disconnect(host); break;
        case 'expectFirst': hosting.expectFirstConnect(host); break;
        case 'holdStarts': releases.push(hosting.holdStarts(host)); break;
        case 'releaseStarts': releases.shift()!(); break;
        case 'consider': hosting.considerProgramUpdate(host); break;
        case 'supports': tell('supports', hosting.hostService.supports(host, 'retireIfIdle')); break;
        case 'restarted': sessionManager.emit('pty-host-restarted'); break;
        case 'change': sessionManager.emit('activity'); sessionManager.emit('turn-ended'); break;
        case 'link':
          sessionManager.emit('remote-link', { hostId: host, state: step.state, detail: step.detail ?? null });
          await settle();
          if (await lookForAgents(host)) tell('agents may differ', host);
          break;
        case 'row':
          if (step.gone) rows.delete(host);
          else rows.set(host, { ...rows.get(host)!, removed_at: step.removedAt ?? null });
          break;
        case 'rowsFail': rowsFail = step.message; break;
        case 'leases': leases = step.leases; leasesChanged(); break;
        case 'asset': found = { version: step.version, problem: step.problem }; break;
        case 'program': version = step.version; daemonPid += 1; break;
        case 'terminal': Object.assign(terminal, step.alive === undefined ? {} : { alive: step.alive }, step.safe === undefined ? {} : { safe: step.safe }); break;
        case 'whose': {
          const remote = hosting.remoteOfProjectPath(step.path);
          tell('whose', step.path, { remote, git: remoteGitRunnerFor(step.path) !== null, worktrees: remoteWorktreeBackendFor(step.path) !== null, access: remote ? hostAccessFor(remote.hostId)!.hostId : null });
          break;
        }
        case 'launch':
          void outcomeOf((async () => {
            const launch = await resolveRemoteLaunch({ projectPath: step.path, cwd: step.path, adapter: { name: 'agent', displayName: 'Agent', remoteCliName: 'agent' } as never });
            if (step.removes) await launch!.place.files.removeFiles(['/home/dev/.agent.json'], { '/home/dev/.agent.json': 'as it was' });
            return launch && { home: launch.place.home, localHome: launch.place.localHome, remote: launch.remote };
          })()).then((outcome) => tell('launch', outcome));
          break;
        case 'probe': void hosting.probeAgent(HOST, step.cli).then((probe) => tell('probe', probe)); break;
        case 'advance':
          for (let ms = 0; ms < step.ms; ms += TICK_MS) {
            mock.timers.tick(TICK_MS);
            await settle();
          }
          break;
      }
      if (!step.together) await settle();
    }
    return calls;
  } finally {
    hosting.status.dispose();
    mock.timers.reset();
    resetAgentListForTests();
    for (const release of [setRemoteLaunchResolver, setRemoteGitResolver, setRemoteWorktreeResolver, setRemoteProjectLookup, setRemoteTeamFileHost, setHostAccessLookup, setPortForwardPlan]) (release as (none: null) => void)(null);
    PATHS.configDir = configDir;
    os.hostname = hostname;
    Object.assign(SshHostRepository.prototype, { list, getById });
    Object.assign(devPortRepository, { listAll, onChange });
    [remoteHostReporter.report, remoteProgramUpdateReporter.report] = reports;
  }
}

const TWO = 'host-2-of-two';
const link = (state: LinkState, detail?: string): HostingStep => ({ do: 'link', state, ...(detail ? { detail } : {}) });
const up = link('connected');
const down = link('reconnecting', 'Connection reset by peer');
const only = (name: 'connect' | 'disconnect' | 'expectFirst' | 'holdStarts' | 'consider' | 'supports' | 'connectAll' | 'releaseStarts' | 'restarted' | 'change' | 'free'): HostingStep => ({ do: name });
const connect = only('connect');
const connectAll = only('connectAll');
const holdStarts = only('holdStarts');
const releaseStarts = only('releaseStarts');
const advance = (ms: number): HostingStep => ({ do: 'advance', ms });
const upFor = (ms: number): HostingStep[] => [up, advance(ms)];
const hold = (method: Method): HostingStep => ({ do: 'hold', method });
const throwing = (method: Method, throws: string): HostingStep => ({ do: 'answer', method, throws });
const failing = (fails: InstallFails, always = false): HostingStep => ({ do: 'answer', method: 'install', value: { fails }, always });
const timedOut = (always = false): HostingStep => failing({ name: 'HostInstallError', code: 'failed', step: 'probe', exitCode: 255, message: 'ssh: connect to host lab port 22: Connection timed out' }, always);
const works: HostingStep = { do: 'answer', method: 'install', value: { directory: '/home/dev/.kangentic', relayCommand: 'relay', installed: true }, always: true };
const row = (named: { gone?: boolean; removedAt?: string }): HostingStep => ({ do: 'row', ...named });
const terminal = (named: { alive?: boolean; safe?: boolean }): HostingStep => ({ do: 'terminal', ...named });
const program = (version: string): HostingStep => ({ do: 'program', version });
const launch = (path: string): HostingStep => ({ do: 'launch', path });
const onHost: HostedProject = { id: 'project-1', path: '/work/app', host: HOST };
const ports = { projects: [onHost, { id: 'project-2', path: '/work/other', host: HOST, hidden: true }, { id: 'project-3', path: '/work/here' }], leases: [[5173, 'project-1'], [5174, 'project-2'], [5175, 'project-3']] as Array<[number, string]> };
const older: HostingStep = program('0.62.0');
const REMOVED = '2026-11-06T00:00:00.000Z';

const HOSTINGS: Array<[HostingSetting, HostingStep[]]> = [
  // What a link says of itself.
  [{}, [link('connecting'), up, up, advance(30_000)]],
  [{}, [link('reconnecting', 'ssh: no route'), advance(20_000), up]],
  [{}, [up, link('stopped', 'taken over'), advance(3_000), link('connecting')]],
  // The first connection of a run, and the ones after it.
  [{}, [up, advance(1_250), down, advance(3_000), ...upFor(1_500), down, ...upFor(1_500), only('expectFirst'), down, ...upFor(1_500)]],
  [{}, [up, only('expectFirst'), advance(3_000), up, advance(1_500)]],
  [{}, [up, advance(1_000), up, advance(500)]],
  [{ hosts: [{}, { id: TWO }] }, [up, { do: 'link', state: 'connected', host: TWO }, advance(500), down, advance(1_000)]],
  [{}, [up, holdStarts, advance(2_000), up, advance(1_500), releaseStarts, down, ...upFor(1_500)]],
  [{ hosts: [{}, { id: TWO }] }, [up, { do: 'holdStarts', host: TWO }, advance(1_500), releaseStarts]],
  // Old versions of the program.
  [{ asset: null }, upFor(1_500)],
  [{ asset: '' }, upFor(1_500)],
  [{}, [throwing('pruneVersions', 'no answer'), ...upFor(1_500)]],
  // Which program answers.
  [{}, [only('supports'), up, only('supports'), down, only('supports')]],
  [{}, [throwing('programInfo', 'no answer'), up, only('supports'), advance(1_500)]],
  // One try.
  [{}, [connect, up, connect, only('disconnect')]],
  [{}, [up, connect]],
  [{}, [hold('install'), connect, connect, up, only('free')]],
  [{ asset: null }, [connect, connectAll, advance(6_000)]],
  [{ hosts: [{ removed_at: REMOVED }] }, [connect, connectAll]],
  [{}, [{ do: 'connect', host: 'host-9' }]],
  [{}, [throwing('addHost', 'the pty host did not answer'), connect, advance(6_000)]],
  ...([
    { name: 'HostInstallError', code: 'failed', step: 'probe', exitCode: 255, message: 'Connection refused' },
    { name: 'HostInstallError', code: 'checksum', step: 'install', exitCode: null, message: 'the archive differs' },
    { name: 'HostInstallError', code: 'failed', step: 'asset', message: 'no such version' },
    { name: 'HostInstallError', code: 'failed', step: 'install', exitCode: 1, message: 'no space left' },
    { name: 'HostInstallError', code: 'failed', step: 'install', exitCode: 255, message: 'Connection closed' },
    { name: 'HostInstallError', code: 'failed', step: 'install', exitCode: null, message: 'timed out' },
    { name: 'HostInstallError', code: 'failed', step: 'probe', exitCode: 1, message: 'no such command' },
    { name: 'HostInstallError', code: 'unsupported-os', step: 'probe', exitCode: 0, message: 'not a Linux host' },
    { name: 'HostProgramMismatchError', message: 'not the archive that was meant' },
    { name: 'RangeError', message: 'out of range' },
    { message: 'spawn ssh ENOENT' },
  ] satisfies InstallFails[]).map((fails): [HostingSetting, HostingStep[]] => [{}, [failing(fails), connect]]),
  // Every host, tried again while the network is down.
  [{ hosts: [{}, { id: TWO, destination: 'two', key_path: '/keys/two' }, { id: 'host-3', removed_at: REMOVED }] }, [hold('install'), timedOut(), connectAll, only('free'), only('free'), { do: 'unhold', method: 'install' }, advance(5_000), up, { do: 'link', state: 'connected', host: TWO }]],
  [{}, [timedOut(true), connectAll, advance(5_000 + 10_000 + 20_000 + 40_000 + 60_000), works, advance(60_000)]],
  [{}, [failing({ name: 'HostInstallError', code: 'failed', step: 'probe', exitCode: 255, message: 'dev@lab: Permission denied (publickey).' }, true), connectAll, advance(6_000)]],
  [{}, [timedOut(true), connect, advance(6_000)]],
  [{}, [timedOut(true), connectAll, advance(4_000), connect, advance(6_000)]],
  [{}, [timedOut(true), connectAll, advance(4_000), connectAll, advance(4_750), advance(250)]],
  [{}, [timedOut(true), connectAll, row({ removedAt: REMOVED }), advance(16_000)]],
  [{}, [timedOut(true), connectAll, row({ gone: true }), advance(16_000)]],
  [{}, [timedOut(true), connectAll, holdStarts, advance(5_000), releaseStarts, advance(16_000)]],
  [{}, [timedOut(), hold('addHost'), connectAll, advance(5_000), only('free'), advance(6_000)]],
  [{}, [{ do: 'rowsFail', message: 'the database is locked' }, connectAll, connect]],
  // The process that holds the links starts anew.
  [ports, [only('restarted'), connect, up, advance(1_000), terminal({ alive: true }), only('restarted'), up, advance(1_000)]],
  [{}, [connect, up, timedOut(true), only('restarted'), advance(16_000)]],
  // The ports of a host's projects.
  [ports, [connectAll, up, advance(1_000), { do: 'leases', leases: [[5180, 'project-1'], [5173, 'project-1']] }, advance(1_000), { do: 'leases', leases: [] }, advance(1_000)]],
  [ports, [connect, up, advance(1_000), only('disconnect'), connect, up, advance(1_000)]],
  // Starts on a host.
  [{ projects: [onHost] }, [holdStarts, launch('/work/app'), releaseStarts, launch('/work/app'), launch('/work/app'), up, launch('/work/app'), row({ removedAt: REMOVED }), launch('/work/app')]],
  [{ hosts: [{}, { id: TWO }], projects: [onHost] }, [{ do: 'holdStarts', host: TWO }, { do: 'launch', path: '/work/app', removes: true }, launch('/work/other')]],
  [{ projects: [onHost] }, [{ do: 'answer', method: 'runCommand', value: { code: 127, stdout: '', stderr: 'agent: command not found', timedOut: false } }, launch('/work/app'), { do: 'probe', cli: 'agent' }, { do: 'probe', cli: 'agent' }]],
  // A newer program for the host, once what runs there was taken back.
  [{ updates: true, projects: [onHost] }, [older, hold('firstConnected'), up, advance(3_000), only('free'), launch('/work/app'), down, program(APP), up, launch('/work/app'), advance(1_500)]],
  [{ updates: true }, [older, throwing('firstConnected', 'it broke'), ...upFor(1_500), only('consider')]],
  [{ updates: true }, [older, terminal({ alive: true, safe: false }), ...upFor(2_000), only('change'), terminal({ safe: true }), only('change'), advance(2_000), down, program(APP), up, advance(1_500)]],
  [{ updates: true }, [older, terminal({ alive: true, safe: false }), ...upFor(2_000), holdStarts, terminal({ safe: true }), only('change'), advance(3_000), releaseStarts, only('consider'), advance(2_000)]],
  [{ updates: true, asset: null }, [older, ...upFor(1_500), only('consider')]],
  [{ updates: true }, [older, only('consider'), up, only('consider')]],
  [{}, [older, ...upFor(1_500), only('consider')]],
];

const died = (step: HostInstallStep, exitCode: number, message = `ssh exited with ${exitCode}`): HostingStep => failing({ name: 'HostInstallError', code: 'failed', step, exitCode, message });
const noArchive = (hostArch: string | null, always = false): HostingStep => failing({ name: 'HostInstallError', code: 'unsupported-arch', step: 'probe', exitCode: null, hostArch, message: 'This host is x86_64, and this build carries the helper for arm64.' }, always);
const finds = (version: string | null, problem?: string): HostingStep => ({ do: 'asset', version, ...(problem ? { problem } : {}) });
const notThere = { asset: null, problem: 'file_missing', mayArrive: true };

/** The first connection, tried again when `ssh` died or the program of an updated app is not there yet. */
const FIRST_CONNECTS: Array<[HostingSetting, HostingStep[]]> = [
  [notThere, [connectAll, advance(4_750), finds(APP), advance(250), up]],
  [notThere, [connectAll, advance(6 * 60_000)]],
  [notThere, [connect, advance(6_000)]],
  [notThere, [connectAll, advance(1_000), connect, advance(10_000)]],
  [notThere, [connectAll, row({ removedAt: REMOVED }), advance(16_000)]],
  [{ ...notThere, mayArrive: false }, [connectAll, advance(6_000)]],
  [{ asset: null, mayArrive: true }, [connectAll, connect]],
  [{ asset: null, problem: 'no_manifest' }, [connect]],
  // Another failure between two looks: the five minutes begin again.
  [notThere, [connectAll, finds(APP), timedOut(), advance(5_000), finds(null, 'wrong_version'), advance(6 * 60_000)]],
  // One archive of two is missing. Without anything wrong in the look, the app has no program for that host.
  [{ problem: 'file_missing', mayArrive: true }, [noArchive('x64', true), connectAll, advance(4_750), works, finds(APP), advance(250)]],
  [{ problem: 'file_missing' }, [noArchive('x64'), connect]],
  [{ problem: 'file_missing', mayArrive: true }, [noArchive(null), connectAll, advance(6_000)]],
  [{ mayArrive: true }, [noArchive('x64'), connectAll, advance(6_000)]],
  [{ problem: 'bad_entry' }, [connect, up]],
  // How `ssh` ended.
  ...([['install', 4_294_967_295], ['probe', 4_294_967_295], ['install', -1], ['install', 256]] as const).map(([step, exitCode]): [HostingSetting, HostingStep[]] => [{}, [died(step, exitCode), connectAll, advance(5_000), up]]),
  ...([['install', 1], ['install', 254], ['install', 0], ['probe', 254], ['install', 255]] as const).map(([step, exitCode]): [HostingSetting, HostingStep[]] => [{}, [died(step, exitCode), connectAll, advance(6_000)]]),
  [{}, [died('probe', -1, 'dev@lab: Permission denied (publickey).'), connectAll, advance(6_000)]],
  [{}, [died('install', -1), connect, advance(6_000)]],
];
export const hostingNewer = { 'hosting-first-connect': { call: runHosting, inputs: FIRST_CONNECTS, files: (): Record<string, string> => installId('linux')(), platform: 'linux' as const } };

const pathsOn = (platform: Platform): Array<[HostingSetting, HostingStep[]]> => {
  const at = (...names: string[]): string => place(platform, ...names);
  const slash = platform === 'linux' ? '/' : '\\';
  const projects = [
    { id: 'here', path: at('work', 'here') },
    { id: 'project-1', path: at('work', 'App'), host: HOST, folder: '/home/dev/app' },
    { id: 'project-2', path: at('work', 'hidden'), host: TWO, folder: '/srv/hidden', hidden: true },
  ];
  const paths = [at('work', 'here'), at('work', 'App'), `${at('work', 'App')}${slash}`, at('work', 'app'), at('work', 'x', '..', 'App'), at('work', 'hidden'), at('work', 'App', 'src'), at('work', 'App2')];
  return [[{ projects }, [...paths.map((path): HostingStep => ({ do: 'whose', path })), ...paths.map(launch)]]];
};

const installId = (platform: Platform) => (): Record<string, string> => ({ [place(platform, 'config', 'remote-install-id')]: '11111111-2222-4333-8444-555555555555' });
export const hosting = {
  hosting: { call: runHosting, inputs: HOSTINGS, files: installId('linux'), platform: 'linux' as const },
  ...onEach('hosting-paths', (platform) => ({ call: runHosting, inputs: pathsOn(platform), files: installId(platform), platform })),
};