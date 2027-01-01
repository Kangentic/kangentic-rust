import { mock } from 'node:test';
import { createSpawnAgentProbe, probeAgentOnHost, versionFromOutput } from '../../../../../src/main/remote/host-agent-probe';
import { readHostAssets } from '../../../../../src/main/remote/host-assets';
import { copyAttachmentsToHost, withAttachmentsOnHost, withFailedAttachmentsNoted, type AttachmentCopyFailure } from '../../../../../src/main/remote/host-attachments';
import { agentPathsForProject, agentPathsForProjectPath, setRemoteProjectLookup } from '../../../../../src/main/remote/host-paths';
import { boundedHostEnvironment, hostScriptRunner } from '../../../../../src/main/remote/host-script';
import { copyHostFile, hostFileSizes, readHostBytes, readHostRange, setHostAccessLookup, writeHostBytes, type HostAccess } from '../../../../../src/main/remote/host-transfer';
import {
  HOST_TEAM_PENDING_REASON, HOST_TEAM_TOO_LARGE_REASON, HOST_TEAM_UNREACHABLE_REASON, HOST_TEAM_WRITE_FAILED_REASON, LOG_HAS_DETAILS_REASON,
  classifyHostTeamRead, hostTeamFilePath, readHostTeamFile, setRemoteTeamFileHost, teamNotAppliedWarning, writeHostTeamFile,
} from '../../../../../src/main/remote/remote-board-config';
import { RemoteHostService, sshArgsFor } from '../../../../../src/main/remote/remote-host-service';
import { hostRequestWaitOf, HostRequestUnansweredError } from '../../../../../src/main/remote/link/host-request-unanswered-error';
import type { InstalledHost } from '../../../../../src/main/remote/link/host-installer';
import type { RemoteLinkState } from '../../../../../src/main/remote/link/remote-link';
import type { HostCommandRequest, HostCommandResult, HostWriteResult, RemoteHostRequest } from '../../../../../src/main/remote/protocol/messages';
import { RefusalError } from '../../../../../src/shared/error-reporting/refusal';
import type { ProjectRemote, SshHost } from '../../../../../src/shared/types';

const sum = (bytes: Uint8Array): number => bytes.reduce((total, byte) => (total * 31 + byte) % 1_000_000_007, 0);
export const sumOf = (text: string): number => sum(Buffer.from(text, 'utf8'));
export const settle = async (): Promise<void> => {
  for (let round = 0; round < 6; round += 1) await new Promise((resolve) => { setImmediate(resolve); });
};
export const describeError = (error: unknown): unknown => {
  const { name, message, code, cause } = error as Error & { code?: string; cause?: Error };
  return { name, message, ...(code ? { code } : {}), ...(error instanceof RefusalError ? { refusal: true } : {}), ...(cause ? { cause: { name: cause.name, message: cause.message } } : {}) };
};
export const outcomeOf = async (work: Promise<unknown>): Promise<unknown> => work.then((returned) => ({ returned: returned ?? null }), (error: unknown) => ({ threw: describeError(error) }));

export type AnswerStep<Method> =
  /** The next answer to this method, or with `always` every later one. */
  | { do: 'answer'; method: Method; value?: unknown; throws?: string; code?: string; always?: boolean }
  /** Later calls of this method wait until a `free` lets the oldest go on. */
  | { do: 'hold' | 'unhold'; method: Method }
  | { do: 'free' };
/** Answers by method, which steps queue, hold and let go. */
export function answersInTurn<Method extends string>(): { ask(method: Method, usual: () => unknown): Promise<never>; take(step: AnswerStep<Method>): void } {
  type Given = { value?: unknown; throws?: string; code?: string };
  const next = new Map<Method, Given[]>();
  const always = new Map<Method, Given>();
  const holding = new Set<Method>();
  const gates: Array<() => void> = [];
  return {
    async ask(method, usual) {
      if (holding.has(method)) await new Promise<void>((resolve) => { gates.push(resolve); });
      const answer: Given = next.get(method)?.shift() ?? always.get(method) ?? { value: usual() };
      if (answer.throws !== undefined) throw Object.assign(new Error(answer.throws), answer.code ? { code: answer.code } : {});
      return answer.value as never;
    },
    take(step) {
      switch (step.do) {
        case 'answer':
          if (step.always) always.set(step.method, step);
          else next.set(step.method, [...(next.get(step.method) ?? []), step]);
          break;
        case 'hold': holding.add(step.method); break;
        case 'unhold': holding.delete(step.method); break;
        case 'free': gates.shift()!(); break;
      }
    },
  };
}

// ---- The host service, one step after the other, with every install and every request held until a step ends it.

type ServiceHost = Pick<SshHost, 'name' | 'destination' | 'key_path' | 'removed_at'>;
interface ServiceSetting {
  hosts?: Record<string, Partial<ServiceHost>>;
  assets?: number;
  sessions?: Record<string, Array<{ sessionId: string; ptyId: number }>>;
  /** What the host asks for at sign-in. `fails` when even that cannot be asked. */
  prompt?: string | null;
  promptFails?: boolean;
}
type ServiceStep =
  | { do: 'connect' | 'disconnect'; host: string; as: string }
  /** The oldest install that still runs ends, well or with these words. */
  | { do: 'installed'; fails?: string }
  /** The oldest request on its way is answered. */
  | { do: 'answer'; with?: unknown }
  | { do: 'refuse'; name?: string; message: string; unanswered?: boolean }
  | { do: 'link'; host: string; state: RemoteLinkState }
  | { do: 'call'; as: string; method: string; args: unknown[] }
  | { do: 'end'; as: string; host: string; projects: string[]; timeoutMs?: number; pollMs?: number; keep?: string[]; only?: string[]; letGo?: boolean }
  /** What the app has let go of from now on. */
  | { do: 'letGo'; ids: string[] }
  | { do: 'forget' | 'look'; host: string }
  | { do: 'advance'; ms: number };

const START_MS = 1_000_000;

async function runServiceScript(setting: ServiceSetting, steps: ServiceStep[]): Promise<unknown> {
  mock.timers.enable({ apis: ['setTimeout', 'Date'], now: START_MS });
  const at = (): number => Date.now() - START_MS;
  const told: unknown[] = [];
  const answers: unknown[] = [];
  const installs: Array<{ resolve: (installed: InstalledHost) => void; reject: (error: Error) => void }> = [];
  const requests: Array<{ resolve: (answer: unknown) => void; reject: (error: Error) => void }> = [];
  const hosts = setting.hosts ?? { a: {} };
  let letGo: string[] = [];
  const service = new RemoteHostService({
    sshPath: 'ssh',
    hosts: {
      getById: (hostId) => (hosts[hostId] ? { id: hostId, name: 'Lab', destination: 'dev@lab', key_path: null, key_created: false, created_at: '', removed_at: null, reveal_pending: false, ...hosts[hostId] } as SshHost : undefined),
      list: () => [],
    },
    send: (request: RemoteHostRequest) => {
      const { raw, ...rest } = request as RemoteHostRequest & { raw?: Buffer };
      told.push({ at: at(), request: rest, ...(raw ? { raw: raw.toString('utf8') } : {}) });
      return new Promise((resolve, reject) => { requests.push({ resolve, reject }); });
    },
    asset: () => Array.from({ length: setting.assets ?? 1 }, () => ({ version: '1.0.0', sha256: 'a', arch: 'x64' as const, filePath: '/x' })),
    identity: { installId: 'install-a', label: 'a test computer' },
    createRunner: ((config: { args: string[] }) => config) as never,
    install: ((run: { args: string[] }) => {
      told.push({ at: at(), install: run.args });
      return new Promise((resolve, reject) => { installs.push({ resolve, reject }); });
    }) as never,
    liveSessions: (hostId) => setting.sessions?.[hostId] ?? [],
    ...(setting.prompt === undefined && !setting.promptFails ? {} : {
      captureKeyPrompt: async (args: string[]) => {
        told.push({ at: at(), prompt: args });
        if (setting.promptFails) throw new Error('no prompt');
        return setting.prompt ?? null;
      },
    }),
  });
  const watch = (as: string, work: Promise<unknown>): void => {
    void work.then(
      (result) => answers.push({ at: at(), as, result: result ?? null }),
      (error: unknown) => answers.push({ at: at(), as, error: describeError(error), wait: hostRequestWaitOf(error) }),
    );
  };
  try {
    for (const step of steps) {
      switch (step.do) {
        case 'connect': watch(step.as, service.connect(step.host)); break;
        case 'disconnect': watch(step.as, service.disconnect(step.host)); break;
        case 'installed': {
          const install = installs.shift();
          if (step.fails === undefined) install?.resolve({ directory: '/home/dev/.kangentic', relayCommand: 'relay', installed: true } as InstalledHost);
          else install?.reject(new Error(step.fails));
          break;
        }
        case 'answer': requests.shift()?.resolve(step.with); break;
        case 'refuse': {
          const error = step.unanswered ? new HostRequestUnansweredError(step.message, 'no_answer', { hostGap: 'yes' }) : new Error(step.message);
          if (step.name) error.name = step.name;
          requests.shift()?.reject(error);
          break;
        }
        case 'link': service.noteLinkState(step.host, step.state); break;
        case 'call': watch(step.as, Reflect.apply(Reflect.get(service, step.method) as (...values: unknown[]) => Promise<unknown>, service, step.args)); break;
        case 'end':
          watch(step.as, service.endSessionsLeftRunning(step.host, new Set(step.projects), {
            ...(step.timeoutMs === undefined ? {} : { timeoutMs: step.timeoutMs }), ...(step.pollMs === undefined ? {} : { pollMs: step.pollMs }),
            ...(step.keep ? { keepSessionIds: new Set(step.keep) } : {}), ...(step.only ? { onlySessionIds: new Set(step.only) } : {}),
            ...(step.letGo ? { isLetGo: (sessionId: string) => letGo.includes(sessionId) } : {}),
          }));
          break;
        case 'letGo': letGo = step.ids; break;
        case 'forget': service.forgetProgram(step.host); break;
        case 'look': {
          const version = service.programVersion(step.host);
          told.push({
            at: at(), connected: service.isConnected(step.host), all: service.connectedHosts(), link: service.linkState(step.host),
            version: version === undefined ? 'not said' : version, supports: [service.supports(step.host, 'hostInfo'), service.supports(step.host, 'retireIfIdle')],
          });
          break;
        }
        case 'advance': for (let passed = 0; passed < step.ms; passed += 1) { mock.timers.tick(1); await Promise.resolve(); } break;
      }
      await settle();
    }
    return { told, answers };
  } finally {
    mock.timers.reset();
  }
}

const connect = (as = 'connect', host = 'a'): ServiceStep => ({ do: 'connect', host, as });
const disconnect = (as = 'disconnect', host = 'a'): ServiceStep => ({ do: 'disconnect', host, as });
const call = (as: string, method: string, ...args: unknown[]): ServiceStep => ({ do: 'call', as, method, args });
const answer = (value?: unknown): ServiceStep => ({ do: 'answer', ...(value === undefined ? {} : { with: value }) });
const installed: ServiceStep = { do: 'installed' };
const failed = (fails: string): ServiceStep => ({ do: 'installed', fails });
const look = (host = 'a'): ServiceStep => ({ do: 'look', host });
const linkIs = (state: RemoteLinkState, host = 'a'): ServiceStep => ({ do: 'link', host, state });
const wait = (ms: number): ServiceStep => ({ do: 'advance', ms });
const refuse = (message: string, name?: string): ServiceStep => ({ do: 'refuse', message, ...(name ? { name } : {}) });
const ask = (as = 'ask', host = 'a'): ServiceStep => call(as, 'listeningPorts', host);
const PORTS = { ports: [3000, 5173] };
const INFO = { home: '/home/dev', shellPath: '/bin/bash', shellName: 'bash' };
const program = (version: string | null): unknown => ({ version, startedAt: '2026-01-01T00:00:00.000Z', liveSessions: 0, installedVersions: [] });
const record = (sessionId: string, extra: Record<string, unknown> = {}): Record<string, unknown> => ({
  sessionId, taskId: null, projectId: 'p1', pid: 4000, alive: true, exitCode: null, wirePtyId: null, inAltScreen: false, ...extra,
});
const snapshot = (...sessions: unknown[]): ServiceStep => answer({ ownerEpoch: 1, daemonPid: 100, daemonStartedAt: '2026-01-01T00:00:00.000Z', sessions });
const commandDone = answer({ code: 0, stdout: '', stderr: '', timedOut: false });
const end = (extra: Partial<Extract<ServiceStep, { do: 'end' }>> = {}): ServiceStep => ({ do: 'end', as: 'end', host: 'a', projects: ['p1'], ...extra });
const DENIED = 'dev@lab: Permission denied (publickey).';
const unanswered: ServiceStep = { do: 'refuse', message: 'no answer', unanswered: true };

const serviceScripts: Array<[ServiceSetting, ServiceStep[]]> = [
  [{}, [look(), connect(), installed, look(), answer(), look(), connect('again'), installed, answer(), disconnect(), look(), answer()]],
  [{ sessions: { a: [{ sessionId: 's1', ptyId: 4 }] }, hosts: { a: { key_path: '/keys/lab' }, b: {} } }, [connect(), installed, answer(), connect('b', 'b'), installed, answer(), look(), disconnect(), look()]],
  [{ hosts: { a: { removed_at: '2026-01-01' }, b: { destination: '-oProxyCommand=calc' } } }, [connect('removed'), connect('option', 'b'), connect('unknown', 'zzz'), ask(), ask('b', 'b')]],
  [{ assets: 0 }, [connect(), ask(), refuse('This host is not connected.', 'HostUnreachableError')]],
  // One install for all who ask, and a failure is not remembered.
  [{}, [connect('one'), connect('two'), failed('ssh: \r\n  could not   reach \u00a0\n\n lab '), look(), ask(), refuse('This host is not connected.', 'HostUnreachableError'), connect('three'), installed, answer(), look(), ask('later'), refuse('x', 'HostUnreachableError')]],
  [{}, [connect(), installed, refuse('the links are gone'), look(), ask(), refuse('x', 'HostUnreachableError'), disconnect(), answer(), ask('after'), refuse('x', 'HostUnreachableError')]],
  // A refused sign-in.
  [{ prompt: "Enter passphrase for key '/k':" }, [connect(), failed(DENIED), connect('again'), failed(`permission DENIED\nEnter passphrase for key '/k':`), connect('else'), failed('timed out')]],
  [{ prompt: null }, [connect(), failed(DENIED)]],
  [{ prompt: '' }, [connect(), failed(DENIED)]],
  [{ promptFails: true }, [connect(), failed(DENIED)]],
  [{ prompt: 'Enter', hosts: { a: { key_path: '/k' } } }, [connect(), failed(DENIED)]],
  // A disconnect in the middle.
  [{}, [connect(), disconnect(), answer(), connect('second'), connect('third'), ask(), installed, look(), installed, answer(), look(), answer(PORTS)]],
  [{}, [connect(), disconnect(), answer(), connect('second'), ask(), failed('dropped'), installed, answer(), answer(PORTS), look()]],
  [{}, [connect(), disconnect(), answer(), failed('dropped'), ask(), refuse('x', 'HostUnreachableError')]],
  [{}, [connect(), installed, disconnect(), answer(), answer(), look(), ask(), refuse('x', 'HostUnreachableError')]],
  [{}, [connect(), ask(), disconnect(), answer(), installed]],
  [{}, [connect(), disconnect(), answer(), connect('second'), ask(), installed, failed('no route'), look()]],
  // A request made while the host connects.
  [{}, [connect(), ask(), wait(5), installed, wait(5), answer(), answer(PORTS)]],
  [{}, [connect(), ask(), failed('no route')]],
  [{}, [connect(), ask(), wait(29_999), ask('late'), wait(1), wait(100), installed, answer(), answer(PORTS)]],
  [{ hosts: { a: { name: '' } } }, [connect(), ask(), wait(30_000), failed('no route'), ask('after'), refuse('x', 'HostUnreachableError')]],
  [{ hosts: { a: { name: '' } } }, [ask(), refuse('x', 'HostUnreachableError'), ask('unknown', 'zzz'), refuse('x', 'HostUnreachableError')]],
  // A Reconnect of a host that is connected.
  [{}, [connect(), installed, answer(), connect('again'), ask(), failed('no route'), answer(PORTS), connect('third'), ask('two'), wait(30_000), answer(PORTS)]],
  // How the link was over a wait.
  [{}, [ask(), wait(7), unanswered, linkIs('connected'), ask('up'), wait(10), linkIs('connected'), unanswered]],
  [{}, [linkIs('connecting'), linkIs('connected'), wait(1), ask(), wait(10), linkIs('reconnecting'), wait(3), unanswered, ask('two'), linkIs('connected'), wait(1), unanswered, ask('three'), unanswered]],
  [{}, [linkIs('connected'), wait(1), linkIs('stopped'), linkIs('connected'), ask(), unanswered, look(), disconnect(), answer(), look(), ask('two'), unanswered]],
  [{}, [ask(), refuse('ENOENT: no such file')]],
  // Every request, word for word.
  [{}, [
    call('info', 'hostInfo', 'a'), answer(INFO), call('info again', 'hostInfo', 'a'), call('remote', 'resolveRemote', 'a', '/srv/x'), disconnect(), answer(), call('new', 'resolveRemote', 'a', '/srv/x'), answer({ ...INFO, shellName: 'fish' }),
    call('write', 'writeFiles', 'a', [{ path: '/f', content: 'x', mode: 384, expect: null }]), answer({ written: 1 }),
    call('write 2', 'writeFiles', 'a', [{ path: '/f', content: 'x', expect: 'y', keepExistingMode: true }], ['/d']), answer({ written: 0, conflicts: ['/f'] }),
    call('raw', 'writeFileRaw', 'a', '/f', 'h\u00e9'), answer({ written: 3 }), call('raw 2', 'writeFileRaw', 'a', '/f', '', 384), answer({ written: 0 }),
    call('patch', 'jsonPatch', 'a', { path: '/j', ops: [{ op: 'set', at: ['a'], value: 1 }] }), answer({ applied: true, changed: true }),
    call('hooks', 'watchHooks', 'a', 's', '/d'), answer({ watching: true }), call('hooks 2', 'watchHooks', 'a', 's', '/d', '/status'), answer({ watching: true }), call('no hooks', 'unwatchHooks', 'a', 's'), answer({ watching: false }),
  ]],
  [{}, [
    call('files', 'watchFiles', 'a', 's', [{ key: 'k', path: '/f' }]), answer({ watching: true, sizes: { k: 3 } }),
    call('files 2', 'watchFiles', 'a', 's', [], [{ key: 'k', directory: '/d', depth: 2, fileName: 'x' }]), answer({ watching: true, sizes: {}, searching: true, restarts: true }), call('files 3', 'watchFiles', 'a', 's', [], []), answer({ watching: true, sizes: {} }),
    call('no files', 'unwatchFiles', 'a', 's'), answer({ watching: false }),
    call('remove', 'removeFiles', 'a', ['/f']), answer({ removed: 1 }), call('remove 2', 'removeFiles', 'a', ['/f'], { '/f': 'x' }), answer({ removed: 0, conflicts: ['/f'] }),
    call('folders', 'removeEmptyDirectories', 'a', ['/d']), answer({ removed: 1 }),
    call('run', 'runCommand', 'a', { file: 'sh', args: ['-c', 'true'], timeoutMs: 5000 }), commandDone,
    call('read', 'readFile', 'a', '/f', 10), answer({ exists: true, content: 'x' }), call('read 2', 'readFile', 'a', '/f'), answer({ exists: false, content: null }),
    call('there', 'pathPresence', 'a', ['/f', '/g']), answer(['present', 'absent']), call('snapshot', 'snapshot', 'a'), snapshot(record('s1')),
    call('prune', 'pruneVersions', 'a', ['1.0.0'], 14), answer({ removed: ['0.9.0'] }),
  ]],
  // A method the program may not have.
  [{}, [
    look(), call('unasked', 'retireIfIdle', 'a', 7), call('program', 'programInfo', 'a'), answer(program('0.64.9')), look(), call('old', 'retireIfIdle', 'a', 7), call('program 2', 'programInfo', 'a'), answer(program('0.65.0')), look(),
    call('new', 'retireIfIdle', 'a', 7), answer({ retired: true, liveSessions: 0 }), { do: 'forget', host: 'a' }, look(), call('program 3', 'programInfo', 'a'), answer(program(null)), look(), disconnect(), answer(), look(),
  ]],
  // Ending what a host still runs.
  [{ sessions: { a: [{ sessionId: 'held', ptyId: 1 }] } }, [end({ keep: ['kept'] }), snapshot(record('left', { pid: 41 }), record('other', { pid: 42, projectId: 'p2' }), record('dead', { alive: false }), record('held'), record('kept'), record('left 2', { pid: 43 })), commandDone, snapshot(record('left')), wait(249), wait(1), snapshot(record('dead', { alive: false }))]],
  [{}, [end({ only: ['s2'] }), snapshot(record('s1'), record('s2', { pid: 9 })), commandDone, snapshot(record('s1')), end({ as: 'none', only: ['s3'] }), snapshot(record('s1')), end({ as: 'empty', only: [] }), snapshot(record('s1'))]],
  [{}, [end({ timeoutMs: 20, pollMs: 10 }), snapshot(record('s1'), record('s2')), commandDone, snapshot(record('s1'), record('s2')), wait(10), snapshot(record('s1')), wait(10), snapshot(record('s1'))]],
  [{}, [end({ timeoutMs: 0 }), snapshot(record('s1')), commandDone, snapshot(record('s1'))]],
  ...[0, -1, 1, 9007199254740992].map((pid): [ServiceSetting, ServiceStep[]] => [{}, [end(), snapshot(record('fine'), record('s1', { pid }))]]),
  [{}, [end(), refuse('x', 'HostUnreachableError'), end({ as: 'two' }), snapshot(record('s1')), refuse('could not run'), end({ as: 'three' }), snapshot(record('s1')), commandDone, refuse('gone')]],
];

const letGo = (...ids: string[]): ServiceStep => ({ do: 'letGo', ids });
const HOLDS: ServiceSetting = { sessions: { a: [{ sessionId: 'old', ptyId: 1 }, { sessionId: 'used', ptyId: 2 }] } };
const bothHeld = snapshot(record('old', { pid: 41 }), record('used', { pid: 42 }));
const letGoScripts: Array<[ServiceSetting, ServiceStep[]]> = [
  // One that was let go of is ended, and one that a session uses never. Without the question both stay.
  [HOLDS, [letGo('old'), end({ letGo: true }), bothHeld, commandDone, bothHeld, wait(250), snapshot(record('used')), end({ as: 'not asked' }), bothHeld]],
  // A session takes it into use while the host is asked, and while its end is waited for.
  [HOLDS, [letGo('old'), end({ letGo: true }), letGo(), bothHeld]],
  [HOLDS, [letGo('old'), end({ letGo: true }), bothHeld, commandDone, letGo(), bothHeld]],
  // A record still says that it runs, and another one is meant.
  [HOLDS, [letGo('old'), end({ letGo: true, keep: ['old'] }), bothHeld, end({ as: 'other', letGo: true, only: ['used'] }), bothHeld]],
];

/** What the desktop app does since it ends the terminals it has let go of. */

// ---- Commands on a host, against answers written out here.

export type Reply = Partial<HostCommandResult> & {
  throws?: string;
  /** The host holds a file of this size and answers a read with the part it is asked for. */
  holds?: number;
  /** Fewer bytes than it was asked for. */
  atMost?: number;
  /** Git printed this many bytes, and the answer to a run ends with the first of them. */
  prints?: number;
};
const byteAt = (index: number): number => (index * 31 + (index >> 8)) % 256;

const SUMMED_SCRIPTS = ['kangentic-transfer', 'kangentic-git', 'kangentic-worktree'];
/** A request with its script and what it sends summed up, and with a transfer's random name as `ID<n>`. */
function summary(request: HostCommandRequest, ids: string[]): unknown {
  const args = request.args.map((arg, index) => {
    if (index === 1 && SUMMED_SCRIPTS.includes(request.args[2])) return `script ${sumOf(arg)}`;
    if (!/^(?=.*[a-z])[0-9a-z]{10,}$/.test(arg)) return arg;
    if (!ids.includes(arg)) ids.push(arg);
    return `ID${ids.indexOf(arg) + 1}`;
  });
  // In one order, because a message's members have none.
  const { file, args: _, timeoutMs, stdin, ...others } = request;
  return { file, args, ...others, ...(stdin === undefined ? {} : { stdin: `${stdin.length}:${sumOf(stdin)}` }), timeoutMs };
}

export function fakeHost(replies: Reply[]): { access: HostAccess; asked: unknown[]; onAsked: { call?: (count: number) => void } } {
  const asked: unknown[] = [];
  const ids: string[] = [];
  const onAsked: { call?: (count: number) => void } = {};
  const access = {
    hostId: 'host-1',
    runCommand: async (request: HostCommandRequest): Promise<HostCommandResult> => {
      const reply = replies[Math.min(asked.length, replies.length - 1)] ?? {};
      asked.push(summary(request, ids));
      onAsked.call?.(asked.length);
      if (reply.throws !== undefined) throw new Error(reply.throws);
      let stdout = reply.stdout ?? 'KG:ok\n';
      if (reply.prints !== undefined) {
        const count = Math.min(reply.prints, Number(request.args[3]), reply.atMost ?? reply.prints);
        stdout = `${reply.stdout ?? 'KG:code:0\n'}KG:size:${reply.prints}\nKG:id:git-12-1700000000\nKG:out:${Buffer.from(Array.from({ length: count }, (_, index) => byteAt(index))).toString('base64')}\n`;
      }
      if (reply.holds !== undefined) {
        const [offset, length] = [Number(request.args[4]), Number(request.args[5])];
        const count = Math.max(0, Math.min(length, reply.atMost ?? length, reply.holds - offset));
        stdout = `welcome\nKG:size:${reply.holds}\nKG:out:${Buffer.from(Array.from({ length: count }, (_, index) => byteAt(offset + index))).toString('base64')}\n`;
      }
      return { code: reply.code === undefined ? 0 : reply.code, stdout, stderr: reply.stderr ?? '', timedOut: reply.timedOut ?? false, ...(reply.error === undefined ? {} : { error: reply.error }) };
    },
  } as unknown as HostAccess;
  return { access, asked, onAsked };
}

export const summed = (bytes: Uint8Array): string => `${bytes.length}:${sum(bytes)}`;

type Transfer =
  | { do: 'read'; path: string; max: number; within?: string }
  | { do: 'range'; path: string; offset: number; length: number; within?: string }
  | { do: 'sizes'; paths: string[] }
  | { do: 'copy'; from: string; to: string; size: number; within?: string }
  | { do: 'write'; path: string; size: number; within?: string; stopAfter?: number; refusal?: string };

async function runTransfer(transfer: Transfer, replies: Reply[]): Promise<unknown> {
  const { access, asked, onAsked } = fakeHost(replies);
  const work = async (): Promise<unknown> => {
    switch (transfer.do) {
      case 'read': {
        const read = await readHostBytes(access, transfer.path, transfer.max, transfer.within);
        return read.kind === 'bytes' ? { ...read, bytes: summed(read.bytes) } : read;
      }
      case 'range': {
        const read = await readHostRange(access, transfer.path, transfer.offset, transfer.length, transfer.within);
        return read.kind === 'bytes' ? { ...read, bytes: summed(read.bytes) } : read;
      }
      case 'sizes': return hostFileSizes(access, transfer.paths);
      case 'copy': return copyHostFile(access, transfer.from, transfer.to, transfer.size, transfer.within);
      case 'write': {
        const stop = new AbortController();
        const end = (): void => stop.abort(transfer.refusal === undefined ? undefined : new RefusalError(transfer.refusal));
        if (transfer.stopAfter === 0) end();
        onAsked.call = (count) => { if (count === transfer.stopAfter) end(); };
        const bytes = Buffer.from(Array.from({ length: transfer.size }, (_, index) => byteAt(index)));
        return writeHostBytes(access, transfer.path, bytes, stop.signal, transfer.within);
      }
    }
  };
  return { ...(await outcomeOf(work()) as object), asked };
}

const FILE = '/home/dev/lab/a b.bin';
const CHUNK = 144 * 1024;
const read = (extra: Partial<Extract<Transfer, { do: 'read' }>> = {}): Transfer => ({ do: 'read', path: FILE, max: 1_000_000, ...extra });
const range = (offset: number, length: number, within?: string): Transfer => ({ do: 'range', path: FILE, offset, length, ...(within === undefined ? {} : { within }) });
const write = (size: number, extra: Partial<Extract<Transfer, { do: 'write' }>> = {}): Transfer => ({ do: 'write', path: FILE, size, ...extra });
const copy = (size: number, within?: string): Transfer => ({ do: 'copy', from: FILE, to: '/home/dev/copy', size, ...(within === undefined ? {} : { within }) });
const said = (stdout: string, extra: Reply = {}): Reply => ({ stdout, ...extra });
const badAnswers: Reply[] = [
  { throws: 'the link is down' }, { error: 'spawn sh ENOENT' }, { error: '', timedOut: true }, said('KG:error:no-home\n', { code: 3 }), said('', { code: 1, stderr: ' sh: not found \n' }), said('', { code: null }), said('KG:refused\n'), said('KG:missing'), said('nothing of ours'),
  said('  KG:size:12x \r\n'), said('KG:size:\n'), said('KG:size:4\nKG:toobig\n'), said('KG:size:4\nKG:out:AAA\n'), said('KG:size:4\nKG:out:AAECAw==\n'), said('KG:size:2\nKG:out:AAECAw==\n'), said('KG:size:4\nKG:out:A-_ B*\u00e9=ZZ\n'), said('KG:size:0\n'),
];
const transfers: Array<[Transfer, Reply[]]> = [
  ...badAnswers.map((reply): [Transfer, Reply[]] => [read(), [reply]]),
  [read({ within: '/home/dev/lab/.app/artifacts' }), [said('KG:refused\n')]], [read({ within: '' }), [said('KG:refused\n')]],
  [read(), [{ holds: CHUNK + 5 }]], [read(), [{ holds: 10, atMost: 4 }]], [read(), [{ holds: 10, atMost: 0 }]], [read(), [{ holds: 10, atMost: 4 }, { holds: 10, atMost: 0 }]], [read(), [{ holds: 10, atMost: 4 }, { holds: 11, atMost: 4 }]],
  ...badAnswers.map((reply): [Transfer, Reply[]] => [range(0, 4), [reply]]),
  [range(2, 3, '/home/dev/lab/x'), [{ holds: 10 }]], [range(8, 30), [{ holds: 10 }]], [range(10, 3), [{ holds: 10 }]], [range(0, 0), [{ holds: 10 }]], [range(0, 4, '/w/x'), [said('KG:refused\n')]],
  [range(7, CHUNK * 6), [{ holds: CHUNK * 5 + 100 }]], [range(0, 10), [{ holds: 10, atMost: 4 }]], [range(0, CHUNK * 2), [{ holds: CHUNK * 3 }, { holds: CHUNK * 3 + 1 }]], [range(0, CHUNK * 2), [{ holds: CHUNK * 3 }, said('KG:missing\n')]],
  [range(0, CHUNK * 6), [{ holds: CHUNK * 6 }, { throws: 'the link is down' }, { holds: CHUNK * 6 }]],
  [{ do: 'sizes', paths: [] }, [{}]], [{ do: 'sizes', paths: ['/a', '/b:c', '/d', '/e'] }, [said('KG:size:1:12\nKG:size:2:-\nKG:size:3\nKG:size:4:\n')]], [{ do: 'sizes', paths: ['/a'] }, [said('KG:size:1:12\nKG:size:2:1\n')]], [{ do: 'sizes', paths: ['/a'] }, [{ throws: 'gone' }]],
  [copy(0), [said('KG:size:12\nKG:ok\n')]], [copy(20 * 1024 * 1024 + 1, '/home/dev/x/y'), [said('KG:size:12\nKG:ok\n')]], [copy(1), [said('KG:size:12\n')]], [copy(1), [said('KG:ok\n')]], [copy(1), [said('KG:refused\n')]], [copy(1, '/w'), [said('KG:refused\n')]], [copy(1), [said('KG:missing\n')]], [copy(1), [said('KG:error:copy\n')]],
  [write(0), [{}]], [write(5), [{}]], [write(CHUNK), [{}]], [write(CHUNK * 2 + 1, { within: '/home/dev/lab/x' }), [{}]],
  [write(5), [said('KG:refused\n')]], [write(5, { within: '/home/dev/lab/x' }), [{}, said('KG:refused\n')]], [write(CHUNK + 1), [{}, said('KG:error:write\n', { code: 3 }), { throws: 'gone' }]], [write(5), [{ throws: 'gone' }]],
  [write(5, { stopAfter: 0 }), [{}]], [write(5, { stopAfter: 0, refusal: 'Canceled.' }), [{}]], [write(CHUNK + 1, { stopAfter: 1 }), [{}]], [write(CHUNK + 1, { stopAfter: 1, refusal: 'Canceled.' }), [{}]], [write(5, { stopAfter: 1 }), [{}]],
];

/** The scripts themselves, which the other recordings only sum up. */
async function transferScripts(): Promise<string[]> {
  const scripts: string[] = [];
  const access = { runCommand: async (request: HostCommandRequest) => { scripts.push(request.args[1]); return { code: 0, stdout: 'KG:size:0\nKG:ok\n', stderr: '', timedOut: false }; } };
  await readHostBytes(access, '/a', 1);
  await hostFileSizes(access, ['/a']).catch(() => undefined);
  await copyHostFile(access, '/a', '/b', 1);
  await writeHostBytes(access, '/a', Buffer.alloc(0));
  return scripts.slice(0, 4);
}

const REMOTE: ProjectRemote = { hostId: 'host-1', path: '/home/dev/lab' };
const PROJECT = '/data/shells/lab';
async function withHost(replies: Reply[] | null, work: () => unknown): Promise<unknown> {
  const host = replies ? fakeHost(replies) : null;
  setRemoteProjectLookup((path) => (path === PROJECT ? REMOTE : null));
  setHostAccessLookup(() => host?.access ?? null);
  try {
    return { ...(await outcomeOf((async () => work())()) as object), asked: host?.asked ?? [] };
  } finally {
    setRemoteProjectLookup(null);
    setHostAccessLookup(null);
  }
}

/** Each variable is this many of this character. */
type Variables = Array<[name: string, length: number, unit: string]>;
const environmentOf = (variables: Variables): Record<string, string> => Object.fromEntries(variables.map(([name, length, unit]) => [name, unit.repeat(length)]));
const environments: Variables[] = [
  [], [['B', 1, '2'], ['A', 1, '1'], ['LONG', 4, 'f']], [['small', 1, 'x'], ['big', 32 * 1024, 'x']], [['ABCD', 32 * 1024 - 4, 'x']], [['ABCD', 32 * 1024 - 3, 'x']], [['E', 11_000, '\u00e9'], ['F', 20_000, '\u00e9']],
  Array.from({ length: 6 }, (_, index) => [`V${index}`, 30_000 + index, 'x']), [['\uff5e', 40_000, 'x'], ['\u{1F600}', 40_000, 'x'], ['z', 40_000, 'x']],
];
const summedEnvironment = (environment: Record<string, string>): unknown => Object.entries(environment).map(([name, value]) => [name, value.length > 20 ? `${value.length}:${sumOf(value)}` : value]);

const ATTACHED = ['/data/shells/lab/.app/a.png', '/data/shells/lab/.app/b.txt', '/elsewhere/c'];
const failure = (hostPath: string, reason: string): AttachmentCopyFailure => ({ hostPath, reason });

const HOST_1_RECORD = JSON.stringify({ kind: 'ssh', hostId: 'host-1', home: '/home/dev', shellName: 'bash', localHome: 'C:\\app\\mirror', roots: [], linuxCliPath: null });
const HOST_1_POSIX = JSON.stringify({ kind: 'ssh', hostId: 'host-1', home: '/home/dev', shellName: 'bash', localHome: '/app/mirror', roots: [], linuxCliPath: null });
const WSL_RECORD = JSON.stringify({ kind: 'wsl', distro: 'Ubuntu', home: '/home/dev', shellName: 'bash', linuxCliPath: null });
const agentPaths = (projectPath: string, remote: ProjectRemote | null, paths: string[], cliTarget: string | null): unknown => {
  const agent = agentPathsForProject({ path: projectPath, remote });
  return {
    location: agent.location, hostId: agent.hostId, shellFolder: agent.shellFolder, projectFolder: agent.projectFolder, roots: agent.roots,
    each: paths.map((path) => [agent.toAgent(path), agent.fromAgent(path), agent.isHostPath(path), agent.mirrorToAgent(path, { cli_target: cliTarget }), agent.sessionFileToAgent(path, { cli_target: cliTarget })]),
  };
};
const WINDOWS_PATHS = ['', 'C:\\shells\\lab', 'c:\\Shells\\lab\\src\\a.ts', 'C:/shells/lab/src', 'C:\\shells\\lab-2\\x', 'C:\\shells\\lab\\..\\x', 'C:\\app\\mirror\\.claude\\x.jsonl', 'D:\\other', '/home/dev/lab', '/home/dev/lab/a b/c', '/home/dev/lab-2', '/home/dev/lab/../x', '/home/dev/Lab/x', 'relative'];
const POSIX_PATHS = ['', '/shells/lab', '/shells/lab/src/a.ts', '/Shells/lab/x', '/shells/lab-2/x', '/shells/lab/../x', '/app/mirror/.claude/x.jsonl', '/home/dev/lab', '/home/dev/lab/a b/c', '/home/dev/lab-2', '/home/dev/lab/../x', 'relative'];

type ProbeStep = { do: 'probe'; host: string; cli: string } | { do: 'forget'; host: string } | { do: 'settle' };
const probe = (host = 'a', cli = 'claude'): ProbeStep => ({ do: 'probe', host, cli });
const settled: ProbeStep = { do: 'settle' };

const sha = 'a'.repeat(64);
const manifest = (assets: unknown, version: unknown = '1.0.0'): string => JSON.stringify({ version, node: 'v24', assets });
const asset = (extra: Record<string, unknown> = {}): Record<string, unknown> => ({ arch: 'x64', file: 'x64.tar.gz', sha256: sha, size: 13, ...extra });
const manifests: Array<string | null> = [
  null, 'null', '5', '"x"', '[]', '{}', manifest([], '0.9'), manifest([], 1), manifest([], null), manifest([], [1, [null, 'x']]), manifest([], { a: 1 }), manifest([], true), manifest(undefined), manifest({}), manifest([]),
  manifest([asset(), asset({ arch: 'arm64', file: 'arm64.tar.gz' })]), manifest([null, 5, [], asset()]),
  manifest([asset({ arch: 'riscv64' }), asset({ arch: null }), asset({ arch: ['x64'] }), asset({ file: '' }), asset({ file: '.' }), asset({ file: '..' }), asset({ file: 'a/b' }), asset({ file: 'a\\b', arch: 'arm64' }), asset({ file: 5 })]),
  manifest([asset({ sha256: sha.toUpperCase() }), asset({ sha256: `${sha}\n` }), asset({ sha256: undefined }), asset({ file: 'gone.tar.gz' }), asset({ file: 'gone.tar.gz', url: 5 })]),
  manifest([asset({ file: 'gone.tar.gz', url: 'https://example.test/gone.tar.gz' }), asset({ file: 'gone.tar.gz', url: 'http://example.test/x' }), asset({ url: 'http://example.test/x' })]),
];

const teamFile = (length: number, unit = 'x'): string => unit.repeat(length);

export const hostAccessNewer = {
  'host-service-let-go': { call: runServiceScript, inputs: letGoScripts },
  ...Object.fromEntries((['win32', 'linux'] as const).map((platform) => [`host-assets-${platform}`, {
    call: (directory: string, version: string, _index: number, cacheDirectory: string | null) => {
      const { assets, ...rest } = readHostAssets(directory, version, { ...(cacheDirectory === null ? {} : { cacheDirectory }), fetchImpl: (() => { throw new Error('nothing is fetched yet'); }) as typeof fetch });
      return { assets: assets.map(({ prepare, ...asset }) => ({ ...asset, prepares: prepare !== undefined })), ...rest };
    },
    platform,
    files: (_directory: string, _version: string, index: number) => ({ ...(manifests[index] === null ? {} : { '/app/host/manifest.json': manifests[index] }), '/app/host/x64.tar.gz': 'bytes', '/app/host/arm64.tar.gz': 'bytes' }),
    inputs: manifests.flatMap((_, index) => (index === manifests.length - 1 ? [null, '', '/data/cache'] : [null]).map((cache) => ['/app/host', '1.0.0', index, cache])),
  }])),
};

export const hostAccess = {
  'ssh-args': {
    call: (destination: string, keyPath: string | null) => sshArgsFor({ destination, key_path: keyPath }),
    inputs: [['dev@lab', null], ['dev@lab', '/keys/a b'], ['lab', ''], ['-J evil', null], ['a b', null]],
  },
  'host-service': { call: runServiceScript, inputs: serviceScripts },
  'agent-paths-win32': {
    call: agentPaths, platform: 'win32' as const,
    inputs: [['C:\\shells\\lab', REMOTE, WINDOWS_PATHS, HOST_1_RECORD], ['C:\\shells\\lab', REMOTE, WINDOWS_PATHS, null], ['C:\\shells\\lab', REMOTE, ['C:\\app\\mirror\\x'], WSL_RECORD], ['C:\\shells\\lab', null, WINDOWS_PATHS, HOST_1_RECORD]],
  },
  'agent-paths-linux': {
    call: agentPaths, platform: 'linux' as const,
    inputs: [['/shells/lab', REMOTE, POSIX_PATHS, HOST_1_POSIX], ['/shells/lab', REMOTE, POSIX_PATHS, 'not json'], ['/shells/lab', null, POSIX_PATHS, HOST_1_POSIX]],
  },
  'agent-paths-by-path': {
    call: (paths: string[]) => { setRemoteProjectLookup((path) => (path === PROJECT ? REMOTE : null)); try { return paths.map((path) => agentPathsForProjectPath(path).hostId); } finally { setRemoteProjectLookup(null); } },
    inputs: [[[PROJECT, '/other']]],
  },
  'version-from-output': {
    call: versionFromOutput,
    inputs: ['1.2.3 (Claude Code)', 'codex-cli 0.98.0-alpha.2', 'v2.0', 'tool 1.2.3+build.5, more', '1.2.3.4', '1.2-', 'none', '', '10.', 'a\n3.4.5\n1.1.1'].map((output) => [output]),
  },
  'probe-agent': {
    call: async (reply: Reply) => {
      const asked: unknown[] = [];
      const answered = await probeAgentOnHost(async (hostId, request) => { asked.push([hostId, request]); if (reply.throws !== undefined) throw new Error(reply.throws); return { code: reply.code === undefined ? 0 : reply.code, stdout: reply.stdout ?? '', stderr: reply.stderr ?? '', timedOut: reply.timedOut ?? false, ...(reply.error === undefined ? {} : { error: reply.error }) }; }, 'host-1', 'claude');
      return { status: answered.status, version: answered.version, detail: answered.detail, asked };
    },
    inputs: [
      { stdout: '2.1.0 (Claude Code)\n' }, { stderr: 'v3.4.5\n' }, { stdout: 'hello' }, { code: 127, stderr: 'not found' }, { error: 'spawn claude ENOENT' }, { error: 'the folder is outside home' }, { error: '', stdout: '1.1.1' }, { timedOut: true, code: null }, { throws: 'the link is down' },
      { code: 1, stderr: '\n  broken \nmore' }, { code: 1, stdout: 'only here\r\nx' }, { code: 1, stderr: ' \n ', stdout: 'not shown' }, { code: 2 }, { code: null },
    ].map((reply) => [reply]),
  },
  'spawn-agent-probe': {
    call: async (steps: ProbeStep[], replies: Reply[]) => {
      const asked: string[] = [];
      const probes = createSpawnAgentProbe(async (hostId, request) => { const reply = replies[Math.min(asked.length, replies.length - 1)]; asked.push(`${hostId} ${request.file}`); await settle(); return { code: reply.code ?? 0, stdout: reply.stdout ?? '', stderr: '', timedOut: false }; });
      const answers: unknown[] = [];
      let running: Array<Promise<{ status: string; version: string | null }>> = [];
      for (const step of [...steps, settled]) {
        if (step.do === 'probe') running.push(probes.probe(step.host, step.cli));
        else if (step.do === 'forget') probes.forgetHost(step.host);
        else { answers.push((await Promise.all(running)).map(({ status, version }) => [status, version])); running = []; }
      }
      return { asked, answers };
    },
    inputs: [
      [[probe(), probe(), settled, probe()], [{ stdout: '1.0.0' }]],
      [[probe(), settled, probe(), settled, probe(), settled, probe()], [{ code: 127 }, { code: 1 }, { stdout: '1.0.0' }]],
      [[probe(), probe('b'), probe('a', 'codex'), settled, { do: 'forget', host: 'a' }, probe(), probe('b'), { do: 'forget', host: 'zzz' }], [{ stdout: '1.0.0' }]],
      [[probe(), { do: 'forget', host: 'a' }, probe(), settled, probe()], [{ stdout: '1.0.0' }, { stdout: '2.0.0' }]],
    ],
  },
  'host-transfer-scripts': { call: transferScripts, inputs: [[]] },
  'host-transfer': { call: runTransfer, inputs: transfers },
  'bounded-environment': {
    call: (variables: Variables) => { const { fits, omitted } = boundedHostEnvironment(environmentOf(variables)); return [summedEnvironment(fits), omitted]; },
    inputs: environments.map((variables) => [variables]),
  },
  'host-script': {
    call: (projectPath: string | null, folder: string, variables: Variables, replies: Reply[] | null) => withHost(replies, () => {
      const run = hostScriptRunner(projectPath, folder);
      return run ? run({ script: 'npm test; "x"', environment: environmentOf(variables), timeoutMs: 60_000 }) : 'runs here';
    }),
    platform: 'linux' as const,
    inputs: [
      [null, PROJECT, [], [{}]], ['', PROJECT, [], [{}]], ['/other', '/other', [], [{}]], [PROJECT, `${PROJECT}/.app/worktrees/4`, [['TASK', 1, 'x']], null],
      [PROJECT, `${PROJECT}/.app/worktrees/4`, [['TASK', 1, 'x'], ['A', 0, 'x']], [{ code: 3, stderr: 'no' }]], [PROJECT, '/outside', [['big', 40_000, 'x'], ['TASK', 1, 'x']], [{ error: 'could not start' }]], [PROJECT, PROJECT, [], [{ throws: 'the link is down' }]],
    ],
  },
  'failed-attachments-noted': {
    call: withFailedAttachmentsNoted,
    inputs: [['\n/a/b.png\n/c', []], ['\n/a/b.png\n/c', [failure('/a/b.png', 'gone')]], ['', [failure('/a/b.png/', 'gone'), failure('', 'x')]], ['\n/a\n\n/a\n /a', [failure('/a', 'r\ns')]]],
  },
  'copy-attachments': {
    call: (projectPath: string | null, localPaths: string[], replies: Reply[] | null) => withHost(replies, () => copyAttachmentsToHost(projectPath, localPaths)),
    platform: 'linux' as const,
    files: () => ({ [ATTACHED[0]]: 'picture', [ATTACHED[1]]: 'words' }),
    inputs: [
      [null, ATTACHED, [{}]], [PROJECT, [], [{}]], ['/other', ATTACHED, [{}]], [PROJECT, ATTACHED, null], [PROJECT, ATTACHED, [{ throws: 'the link is down' }]],
      [PROJECT, ATTACHED.slice(0, 1), [said('KG:size:1:7\n')]], [PROJECT, ATTACHED.slice(0, 1), [said('KG:size:1:6\n'), {}]], [PROJECT, ATTACHED.slice(1, 2), [said('KG:size:1:-\n'), {}]], [PROJECT, ATTACHED.slice(1, 2), [said('KG:size:1:-\n'), said('KG:refused\n')]], [PROJECT, ATTACHED.slice(2), [said('KG:size:1:-\n'), {}]],
    ],
  },
  'attachments-on-host': {
    call: (text: string | null, replies: Reply[] | null) => withHost(replies, () => withAttachmentsOnHost(PROJECT, ATTACHED.slice(0, 1), text === null ? {} : { attachments: text })),
    platform: 'linux' as const,
    files: () => ({ [ATTACHED[0]]: 'picture' }),
    inputs: [['\n/home/dev/lab/.app/a.png\n/x', null], [null, null], ['\n/x', [said('KG:size:1:7\n')]], [null, [said('KG:size:1:7\n')]]],
  },
  'team-file-path': { call: hostTeamFilePath, inputs: ['/home/dev/lab', '/home/dev/lab/', '/home/dev/lab///', '/', ''].map((path) => [path]) },
  'team-messages': {
    call: () => [HOST_TEAM_UNREACHABLE_REASON, HOST_TEAM_TOO_LARGE_REASON, HOST_TEAM_PENDING_REASON, HOST_TEAM_WRITE_FAILED_REASON, LOG_HAS_DETAILS_REASON, teamNotAppliedWarning('Why.')].map((text) => text.message?.replace('{reason}', String(text.values?.reason))),
    inputs: [[]],
  },
  'classify-team-read': {
    call: (exists: boolean, length: number | null, unit: string) => { const read = classifyHostTeamRead({ exists, content: length === null ? null : teamFile(length, unit) }); return read.status; },
    inputs: [[false, 3, 'x'], [false, null, 'x'], [true, null, 'x'], [true, 0, 'x'], [true, 999_999, 'x'], [true, 1_000_000, 'x'], [true, 333_333, '\u20ac'], [true, 333_334, '\u20ac'], [true, 499_999, '\u00e9'], [true, 500_000, '\u00e9'], [true, 250_000, '\u{1F600}']],
  },
  'read-team-file': {
    call: async (reply: { exists: boolean; content: string | null } | { throws: string } | null) => {
      const asked: unknown[] = [];
      setRemoteTeamFileHost(reply ? { readFile: async (...values) => { asked.push(values); if ('throws' in reply) throw new Error(reply.throws); return reply; }, writeFiles: async () => ({ written: 0 }) } : null);
      try {
        const read = await readHostTeamFile('host-1', '/home/dev/lab/kangentic.json');
        return { ...read, ...('error' in read ? { error: (read.error as Error).message } : {}), asked };
      } finally {
        setRemoteTeamFileHost(null);
      }
    },
    inputs: [[null], [{ throws: 'gone' }], [{ exists: false, content: null }], [{ exists: true, content: null }], [{ exists: true, content: '{}' }]],
  },
  'write-team-file': {
    call: async (expected: string | null, reply: HostWriteResult | { throws: string } | null) => {
      const asked: unknown[] = [];
      setRemoteTeamFileHost(reply ? { readFile: async () => ({ exists: false, content: null }), writeFiles: async (...values) => { asked.push(values); if ('throws' in reply) throw new Error(reply.throws); return reply; } } : null);
      try {
        const written = await writeHostTeamFile('host-1', '/k.json', '{}', expected);
        return { written: typeof written === 'string' ? written : { ...written, ...('error' in written ? { error: (written.error as Error).message } : {}) }, asked };
      } finally {
        setRemoteTeamFileHost(null);
      }
    },
    inputs: [[null, null], [null, { written: 1 }], ['old', { written: 1 }], ['', { written: 0, conflicts: ['/k.json'] }], ['old', { written: 1, conflicts: ['/other'] }], ['old', { throws: 'gone' }]],
  },
};
