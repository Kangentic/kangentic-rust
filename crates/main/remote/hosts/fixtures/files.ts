import fs from 'node:fs';
import path from 'node:path';
import { mock } from 'node:test';
import type { SshCliPlace } from '../../../../../src/main/agent/shared/cli-target';
import type { HostAgentProbe } from '../../../../../src/main/remote/host-agent-probe';
import { HostFileSync, pullHostFilesFor, pushHostFilesForSpawn, rememberHostFileSync, resetHostFileSyncState, settleHostFiles, withHostFilePull } from '../../../../../src/main/remote/host-file-sync';
import { createRemoteLaunchResolver, resolveSpawnCli, setRemoteLaunchResolver, type RemoteLaunchResolver } from '../../../../../src/main/remote/remote-launch';
import { remoteHostReporter } from '../../../../../src/main/remote/remote-report';
import type { HostFileWrite } from '../../../../../src/main/remote/protocol/messages';
import { RefusalError } from '../../../../../src/shared/error-reporting/refusal';
import { describeError, outcomeOf, settle } from './host-access';

// ---- An agent's config files on a host, step by step. A path of this computer starts at the project's folder.

type HostMethod = 'read' | 'write' | 'remove' | 'presence';
interface Declared { home?: string[]; project?: string[]; private?: string[] }
type SyncStep =
  /** What the host holds from now on. `null` is no file, and `unreadable` one nobody can read. */
  | { do: 'host'; path: string; text: string | null; times?: number; unreadable?: boolean }
  | { do: 'here'; path: string; text: string | null }
  | ({ do: 'pull'; as: string; from?: string; host?: string; noFiles?: boolean } & Declared)
  | { do: 'push'; as: string; of: string; skip?: boolean }
  | { do: 'spawn'; as: string; of: string | null; session: string }
  | { do: 'giveUp'; of: string }
  | { do: 'remember'; of: string; session: string }
  | { do: 'release'; as: string; session: string }
  /** Someone saves the file right after the host read it out. */
  | { do: 'afterRead'; path: string; text: string; every?: boolean }
  | { do: 'fail'; method: HostMethod; path: string; message: string; code?: string; refusal?: boolean }
  /** Later calls of this kind wait until a `free` lets the oldest go on. */
  | { do: 'hold' | 'unhold'; method: HostMethod }
  | { do: 'free' }
  | { do: 'advance'; ms: number };

const START_MS = 1_000_000;
const hostPathOf = (write: HostFileWrite): string => write.path;

async function runSync(folders: { project: string; mirror: string }, gitFolders: string[], steps: SyncStep[]): Promise<unknown> {
  resetHostFileSyncState();
  mock.timers.enable({ apis: ['Date'], now: START_MS });
  const { report } = remoteHostReporter;
  const { warn } = console;
  const calls: unknown[] = [];
  const told: unknown[] = [];
  const answers: unknown[] = [];
  remoteHostReporter.report = ((error: unknown, options: unknown) => { told.push({ report: [describeError(error), options] }); return false; }) as never;
  console.warn = (line: string) => { told.push({ log: line }); };
  const held = new Map<string, string | null>();
  const modes: Record<string, number> = {};
  const afterReads: Array<Extract<SyncStep, { do: 'afterRead' }>> = [];
  const failures: Array<Extract<SyncStep, { do: 'fail' }>> = [];
  const holding = new Set<HostMethod>();
  const gates: Array<() => void> = [];
  const syncs = new Map<string, HostFileSync>();
  const enter = async (method: HostMethod, hostId: string, paths: string[], detail: unknown): Promise<void> => {
    calls.push([method, hostId, detail]);
    if (holding.has(method)) await new Promise<void>((resolve) => { gates.push(resolve); });
    const failing = failures.findIndex((failure) => failure.method === method && paths.includes(failure.path));
    if (failing < 0) return;
    const [{ message, code, refusal }] = failures.splice(failing, 1);
    throw Object.assign(refusal ? new RefusalError(message) : new Error(message), code ? { code } : {});
  };
  const contentOf = (hostId: string, file: string): string | null => held.get(`${hostId} ${file}`) ?? null;
  const filesOf = (hostId: string): NonNullable<SshCliPlace['files']> => ({
    readFile: async (file) => {
      await enter('read', hostId, [file], file);
      const answer = { exists: held.has(`${hostId} ${file}`), content: contentOf(hostId, file) };
      const next = afterReads.findIndex((read) => read.path === file);
      if (next >= 0) {
        held.set(`${hostId} ${file}`, afterReads[next].text);
        if (!afterReads[next].every) afterReads.splice(next, 1);
      }
      return answer;
    },
    writeFiles: async (files) => {
      await enter('write', hostId, files.map(hostPathOf), files);
      const conflicts = files.filter((file) => file.expect !== undefined && contentOf(hostId, file.path) !== file.expect).map(hostPathOf);
      for (const file of files) {
        if (conflicts.includes(file.path)) continue;
        held.set(`${hostId} ${file.path}`, file.content);
        if (file.mode !== undefined) modes[file.path] = file.mode;
      }
      return { written: files.length - conflicts.length, ...(conflicts.length > 0 ? { conflicts } : {}) };
    },
    removeFiles: async (paths, expect) => {
      await enter('remove', hostId, paths, [paths, expect]);
      const conflicts = paths.filter((file) => expect?.[file] !== undefined && contentOf(hostId, file) !== expect[file]);
      for (const file of paths) if (!conflicts.includes(file)) held.delete(`${hostId} ${file}`);
      return { removed: paths.length - conflicts.length, ...(conflicts.length > 0 ? { conflicts } : {}) };
    },
    pathPresence: async (paths) => {
      await enter('presence', hostId, paths, paths);
      return paths.map((file) => (gitFolders.includes(file) ? 'present' : 'absent'));
    },
    jsonPatch: async () => ({ applied: true, changed: false }),
    runCommand: async () => ({ code: 0, stdout: '', stderr: '', timedOut: false }),
  });
  const here = (file: string): string => path.join(folders.project, ...file.split('/'));
  const answer = (as: string, work: Promise<unknown>): void => { void outcomeOf(work).then((outcome) => { answers.push([as, outcome]); }); };
  try {
    for (const step of steps) {
      switch (step.do) {
        case 'host': {
          const key = step.path.includes(' ') ? step.path : `host-1 ${step.path}`;
          if (step.text === null && !step.unreadable) held.delete(key);
          else held.set(key, step.text === null ? null : step.text.repeat(step.times ?? 1));
          break;
        }
        case 'here':
          if (step.text === null) fs.rmSync(here(step.path), { force: true });
          else {
            fs.mkdirSync(path.dirname(here(step.path)), { recursive: true });
            fs.writeFileSync(here(step.path), step.text);
          }
          break;
        case 'pull': {
          const hostId = step.host ?? 'host-1';
          const place: SshCliPlace = {
            kind: 'ssh', hostId, home: '/home/dev', shellName: 'bash', localHome: folders.mirror, roots: [{ local: folders.project, host: '/home/dev/app/' }],
            ...(step.noFiles ? {} : { files: filesOf(hostId) }),
          };
          const declaration = { home: step.home ?? [], project: step.project ?? [], ...(step.private ? { private: step.private } : {}) };
          const pulling = HostFileSync.pull(declaration, step.from ? here(step.from) : folders.project, place);
          answer(step.as, pulling.then((sync) => { syncs.set(step.as, sync); return 'pulled'; }));
          break;
        }
        case 'push': answer(step.as, syncs.get(step.of)!.push(...(step.skip ? [{ onConflict: 'skip' } as const] : []))); break;
        case 'spawn': answer(step.as, pushHostFilesForSpawn(step.of === null ? null : syncs.get(step.of)!, step.session, () => { told.push({ failed: step.session }); })); break;
        case 'giveUp': syncs.get(step.of)!.abandon(); break;
        case 'remember': rememberHostFileSync(step.session, syncs.get(step.of)!); break;
        case 'release': answer(step.as, settleHostFiles(step.session)); break;
        case 'afterRead': afterReads.push(step); break;
        case 'fail': failures.push(step); break;
        case 'hold': holding.add(step.method); break;
        case 'unhold': holding.delete(step.method); break;
        case 'free': gates.shift()!(); break;
        case 'advance': mock.timers.tick(step.ms); break;
      }
      if (!('together' in step)) await settle();
    }
    const text = (value: string | null): string | null => (value !== null && value.length > 500 ? `${value.length} long` : value);
    const host = Object.fromEntries([...held].sort(([left], [right]) => (left < right ? -1 : 1)).map(([file, value]) => [file, text(value)]));
    return { answers, calls, told, host, modes: Object.entries(modes).sort(([left], [right]) => (left < right ? -1 : 1)) };
  } finally {
    remoteHostReporter.report = report;
    console.warn = warn;
    mock.timers.reset();
  }
}

/** The step after this one follows at once, before anything went on. */
const atOnce = (step: SyncStep): SyncStep => ({ ...step, together: true }) as SyncStep;
const APP = '/home/dev/app';
const TRUST = '.gemini/trustedFolders.json';
const MCP = '.cursor/mcp.json';
const EXCLUDE = `${APP}/.git/info/exclude`;
const GIT = [`${APP}/.git/info`];
const onHost = (file: string, text: string | null, extra: Partial<Extract<SyncStep, { do: 'host' }>> = {}): SyncStep => ({ do: 'host', path: `${APP}/${file}`, text, ...extra });
const here = (file: string, text: string | null): SyncStep => ({ do: 'here', path: file, text });
const pull = (as: string, extra: Partial<Extract<SyncStep, { do: 'pull' }>> = {}): SyncStep => ({ do: 'pull', as, project: [MCP], ...extra });
const push = (of: string, skip = false, as = `push ${of}`): SyncStep => ({ do: 'push', as, of, ...(skip ? { skip } : {}) });
const release = (session: string): SyncStep => ({ do: 'release', as: `release ${session}`, session });
const remember = (of: string, session = of): SyncStep => ({ do: 'remember', of, session });
const fail = (method: HostMethod, file: string, message: string, extra: Partial<Extract<SyncStep, { do: 'fail' }>> = {}): SyncStep => ({ do: 'fail', method, path: file, message, ...extra });
const afterRead = (file: string, text: string, every = false): SyncStep => ({ do: 'afterRead', path: file.startsWith('/') ? file : `${APP}/${file}`, text, ...(every ? { every } : {}) });
const hold = (method: HostMethod): SyncStep => ({ do: 'hold', method });
const unhold = (method: HostMethod): SyncStep => ({ do: 'unhold', method });
const free: SyncStep = { do: 'free' };
const later = (ms: number): SyncStep => ({ do: 'advance', ms });
const PLUGIN = '.opencode/plugins/activity.js';
const COMMENTED = '{\n  // my own notes\n  "theme": "dark"\n}\n';
const SETTINGS = '.gemini/settings.json';

const syncRuns: Array<[string[], SyncStep[]]> = [
  // What a pull does.
  [[], [{ do: 'host', path: `/home/dev/${TRUST}`, text: '{"a":1}' }, onHost(MCP, '{"mine":{}}'), pull('a', { home: [TRUST] })]],
  [[], [here(MCP, 'left over'), pull('a')]], [[], [here(MCP, 'the same'), onHost(MCP, 'the same'), pull('a')]], [[], [pull('a', { project: [], home: [] })]],
  [[], [onHost(MCP, 'x', { times: 999_999 }), pull('a'), here(MCP, null)]], [[], [onHost(MCP, 'x', { times: 1_000_000 }), pull('a')]], [[], [onHost(MCP, '\u00e9', { times: 500_000 }), pull('a')]], [[], [onHost(MCP, null, { unreadable: true }), here(MCP, 'here'), pull('a'), here(MCP, 'new'), push('a')]],
  ...['../outside.json', '/etc/passwd', 'a//b', 'a\\b', '', 'a/..'].map((bad): [string[], SyncStep[]] => [[], [pull('a', { home: [bad] }), pull('b', { project: [bad] })]]), [[], [pull('a', { project: ['./a.json', 'b/./c.json'] }), here('a.json', '1'), push('a')]],
  [[], [pull('a', { private: ['.not/declared.json'] }), pull('b', { private: ['../x'], project: ['../x'] }), pull('c', { noFiles: true, private: ['.not/declared.json'] })]],
  [[], [onHost('b.json', '1'), fail('read', `${APP}/a.json`, 'link dropped', { code: 'ECONNRESET' }), pull('a', { project: ['a.json', 'b.json'] }), onHost('b.json', '2'), pull('b', { project: ['b.json'] })]],
  [[], [fail('read', `${APP}/a.json`, 'first'), fail('read', `${APP}/b.json`, 'second', { refusal: true }), pull('a', { project: ['a.json', 'b.json'] })]],
  // What a push sends.
  [[], [{ do: 'host', path: `/home/dev/${TRUST}`, text: '{"a":1}' }, onHost(MCP, '{}'), pull('a', { home: [TRUST] }), push('a')]], [[], [onHost(MCP, '{}'), pull('a'), here(MCP, '{"k":1}'), push('a'), push('a', false, 'again')]],
  [[], [pull('a', { home: ['x.sh'], project: [MCP, 'secret.json', '.app/hook.sh', 'secret.sh'], private: ['secret.json', 'secret.sh'] }), ...[MCP, 'secret.json', '.app/hook.sh', 'secret.sh'].map((file) => here(file, '{}')), push('a')]],
  [[], [onHost(MCP, '{}'), onHost('secret.json', '{}'), pull('a', { project: [MCP, 'secret.json'], private: ['secret.json'] }), here(MCP, '1'), here('secret.json', '2'), push('a')]],
  ...[false, true].map((skip): [string[], SyncStep[]] => [[], [onHost(MCP, '1'), pull('a'), here(MCP, '1+'), onHost(MCP, '2'), push('a', skip)]]), ...[false, true].map((skip): [string[], SyncStep[]] => [[], [pull('a'), here(MCP, 'ours'), onHost(MCP, 'theirs'), push('a', skip)]]),
  ...[false, true].map((skip): [string[], SyncStep[]] => [[], [onHost(MCP, '1'), onHost('b.json', '1'), pull('a', { project: [MCP, 'b.json'] }), here(MCP, '2'), here('b.json', '2'), afterRead(MCP, 'theirs'), push('a', skip), push('a', skip, 'again')]]),
  ...[false, true].map((skip): [string[], SyncStep[]] => [[], [onHost(MCP, '1'), onHost('b.json', '1'), pull('a', { project: [MCP, 'b.json'] }), here(MCP, null), here('b.json', null), afterRead(MCP, 'theirs'), push('a', skip), push('a', skip, 'again')]]),
  [[], [onHost(MCP, '1'), onHost('b.json', '1'), pull('a', { project: [MCP, 'b.json'] }), here(MCP, '2'), here('b.json', '2'), afterRead(MCP, 'theirs'), afterRead('b.json', 'theirs'), push('a', true)]],
  [[], [onHost(MCP, '1'), pull('a'), here(MCP, null), push('a')]], [[], [onHost(MCP, '1'), pull('a'), here(MCP, null), onHost(MCP, null), push('a')]], [[], [onHost(MCP, '1'), pull('a'), here(MCP, '2'), onHost(MCP, '2'), push('a')]], [[], [onHost(MCP, '1'), pull('a'), here(MCP, '2'), onHost(MCP, null), push('a')]],
  [[], [onHost(MCP, '1'), pull('a'), here(MCP, null), onHost(MCP, null, { unreadable: true }), push('a')]],
  ...(['read', 'write', 'remove'] as const).map((method): [string[], SyncStep[]] => [[], [onHost(MCP, '1'), pull('a'), here(MCP, method === 'remove' ? null : '2'), fail(method, `${APP}/${MCP}`, 'gone', { code: 'EPIPE' }), push('a'), onHost(MCP, '3'), pull('b')]]),
  [[], [onHost('a.json', '1'), onHost('b.json', '1'), pull('a', { project: ['a.json', 'b.json', 'c.json'] }), here('a.json', '2'), here('b.json', null), here('c.json', '2'), fail('remove', `${APP}/b.json`, 'gone'), push('a'), push('a', false, 'again')]],
  // Files that are not plain JSON.
  ...[false, true].map((skip): [string[], SyncStep[]] => [[], [onHost(SETTINGS, COMMENTED), pull('a', { project: [SETTINGS] }), here(SETTINGS, '{}'), push('a', skip)]]),
  ...['\ufeff{"a":1}', '', ' \n\t', '\u00a0', '\ufeff', '{"a":1,}', '[1', '{"a":"\\ud800"}', '1e999', `${'['.repeat(300)}${']'.repeat(300)}`, "{'a':1}", 'null x'].map((text): [string[], SyncStep[]] => [[], [onHost(SETTINGS, text), pull('a', { project: [SETTINGS] }), here(SETTINGS, '{"hooks":{}}'), push('a')]]),
  [[], [onHost('x.txt', COMMENTED), pull('a', { project: ['x.txt'] }), here('x.txt', 'new'), push('a')]], [[], [onHost(SETTINGS, COMMENTED), pull('a', { project: [SETTINGS] }), here(SETTINGS, null), push('a')]],
  // The project's git exclude file.
  ...['# existing\nbuild/\n', 'build/', '', `/${MCP}\r\n`, `  /${MCP}  `, '# kangentic: agent runtime files\n/x', null].map((text): [string[], SyncStep[]] => [GIT, [onHost('.git/info/exclude', text), onHost(SETTINGS, '{}'), pull('a', { project: [SETTINGS, MCP, 'b.json'] }), here(SETTINGS, '1'), here(MCP, '2'), here('b.json', '3'), push('a')]]),
  [GIT, [pull('a', { from: '.kangentic/worktrees/7' }), here(`.kangentic/worktrees/7/${MCP}`, '{}'), push('a')]], [GIT, [pull('a', { from: '../elsewhere' }), here(`../elsewhere/${MCP}`, '{}'), push('a')]], [GIT, [pull('a', { home: [TRUST], project: [] }), here(`../mirror/${TRUST}`, '{}'), push('a')]],
  [GIT, [onHost('.git/info/exclude', 'a\n'), pull('a'), here(MCP, '1'), afterRead(EXCLUDE, 'a\n# kangentic: x\n/other\n'), push('a')]], [GIT, [onHost('.git/info/exclude', 'a\n'), pull('a'), here(MCP, '1'), afterRead(EXCLUDE, `a\n/${MCP}\n`), push('a')]],
  [GIT, [onHost('.git/info/exclude', 'a\n'), pull('a'), here(MCP, '1'), afterRead(EXCLUDE, 'b\n'), afterRead(EXCLUDE, 'c\n'), afterRead(EXCLUDE, 'd\n'), push('a')]], [GIT, [onHost('.git/info/exclude', null, { unreadable: true }), pull('a'), here(MCP, '1'), push('a')]],
  [GIT, [pull('a'), here(MCP, '1'), afterRead(MCP, 'theirs'), push('a', true)]], [[], [pull('a'), here(MCP, '1'), push('a')]],
  ...['ENOTDIR', 'EACCES'].map((code): [string[], SyncStep[]] => [GIT, [pull('a'), here(MCP, '1'), fail('presence', GIT[0], `${code}: lookup failed`, { code }), push('a')]]), [GIT, [pull('a'), here(MCP, '1'), fail('write', EXCLUDE, 'gone'), push('a')]],
  // Several starts at once.
  [[], [pull('a'), here(MCP, '{"first":1}'), pull('b'), push('a'), push('b')]], [GIT, [onHost('.git/info/exclude', '# existing\n'), pull('a'), here(MCP, '1'), pull('b'), here(MCP, '1+2'), push('b')]], [[], [onHost(MCP, '1'), pull('a'), push('a'), onHost(MCP, '2'), pull('b')]],
  [[], [onHost(MCP, '1'), pull('a'), here(MCP, '1+'), later(60_000), pull('b'), later(60_001), onHost(MCP, '2'), pull('c')]], [[], [onHost(MCP, '1'), pull('a'), later(40_000), pull('b'), later(40_000), here(MCP, 'x'), pull('c'), { do: 'giveUp', of: 'b' }, pull('d'), { do: 'giveUp', of: 'c' }, { do: 'giveUp', of: 'd' }, { do: 'giveUp', of: 'd' }, pull('e')]],
  [[], [onHost(MCP, '1'), pull('a'), here(MCP, '1+a'), push('a'), pull('b'), here(MCP, '1+a+b'), push('b'), remember('a'), remember('b'), release('b'), here(MCP, '1'), release('a'), release('a')]],
  [[], [onHost(MCP, '1'), pull('a'), here(MCP, 'k'), push('a'), pull('b'), remember('a'), remember('b'), here(MCP, '1'), release('a'), release('b')]],
  // A release, and what it cannot put back.
  [[], [onHost(MCP, '1'), pull('a'), here(MCP, '2'), push('a'), remember('a', 'session-one'), onHost(MCP, 'theirs'), here(MCP, '1'), release('session-one')]], [[], [onHost(MCP, '1'), pull('a'), here(MCP, '2'), push('a'), remember('a', 'session-one'), here(MCP, '1'), fail('write', `${APP}/${MCP}`, 'not connected', { refusal: true }), release('session-one')]], [[], [release('nobody')]],
  [[], [{ do: 'spawn', as: 'none', of: null, session: 's' }, release('s')]], [[], [onHost(MCP, '1'), pull('a'), here(MCP, '2'), { do: 'spawn', as: 'spawn', of: 'a', session: 's' }, here(MCP, '1'), release('s')]], [[], [onHost(MCP, '1'), pull('a'), here(MCP, '2'), onHost(MCP, '3'), { do: 'spawn', as: 'spawn', of: 'a', session: 's' }, onHost(MCP, '1'), release('s')]],
  // The next session after a release that did not reach the host.
  [[], [onHost(MCP, '1'), pull('a'), here(MCP, '2'), push('a'), remember('a', 'session-one'), here(MCP, '1'), fail('write', `${APP}/${MCP}`, 'not connected', { refusal: true }), release('session-one'), pull('b'), here(MCP, '2'), push('b'), remember('b'), here(MCP, '1'), release('b')]],
  // The line of pushes for one file.
  [[], [pull('a', { project: [PLUGIN] }), here(PLUGIN, 'v1'), push('a'), remember('a'), here(PLUGIN, null), hold('remove'), release('a'), pull('b', { project: [PLUGIN] }), unhold('remove'), free, here(PLUGIN, 'v2'), push('b')]],
  [[], [pull('a', { project: [PLUGIN] }), here(PLUGIN, 'v1'), push('a'), remember('a'), here(PLUGIN, null), atOnce(release('a')), pull('b', { project: [PLUGIN] }), here(PLUGIN, 'v1'), push('b')]],
  [[], [pull('a'), pull('b'), here(MCP, 'v1'), hold('write'), push('a'), push('b'), pull('c'), fail('write', `${APP}/${MCP}`, 'host write failed'), unhold('write'), free]], [[], [pull('a'), pull('b'), pull('c'), here(MCP, 'v1'), hold('read'), push('a'), push('b'), free, push('c'), free, free]],
  [[], [pull('a', { project: ['x.json', 'y.json'] }), pull('b', { project: ['y.json', 'z.json'] }), here('x.json', '1'), here('y.json', '1'), here('z.json', '1'), hold('write'), push('a'), push('b'), free, free]],
  [[], [pull('a'), pull('b', { host: 'host-2' }), here(MCP, 'v1'), hold('write'), push('a'), unhold('write'), push('b'), free]], [[], [pull('a'), here(MCP, 'v1'), hold('read'), pull('b'), unhold('read'), push('a'), free]], [[], [pull('a', { project: ['a.json', 'b.json', 'c.json'] }), here('a.json', '1'), here('b.json', '1'), here('c.json', '1'), hold('read'), push('a'), free, free, free]],
];

/** What `pullHostFilesFor` and `withHostFilePull` do with what they get. */
async function pullsOfPlaces(): Promise<unknown> {
  resetHostFileSyncState();
  const reads: string[] = [];
  let text = '1';
  const files = { readFile: async (file: string) => { reads.push(file); return { exists: true, content: text }; } } as unknown as SshCliPlace['files'];
  const ssh: SshCliPlace = { kind: 'ssh', hostId: 'host-1', home: '/home/dev', shellName: 'bash', localHome: '/data/mirror', roots: [{ local: '/data/shell', host: APP }], files };
  const declares = (project: string[], home: string[] = []): { remoteFiles: () => { home: string[]; project: string[] } } => ({ remoteFiles: () => ({ home, project }) });
  const found: unknown[] = [];
  for (const [adapter, place] of [[{}, ssh], [declares([]), ssh], [declares([MCP]), null], [declares([MCP]), { kind: 'wsl' }], [declares([], [TRUST]), ssh]] as const) found.push((await pullHostFilesFor(adapter, '/data/shell', place)) !== null);
  const attempt = (fails: boolean): Promise<unknown> => outcomeOf(withHostFilePull(async (pulled) => {
    pulled.sync = await pullHostFilesFor(declares(['a.json']), '/data/shell', ssh);
    if (fails) throw new Error('trust failed');
    return 'built';
  }));
  const seen: unknown[] = [];
  for (const [next, fails] of [['1', true], ['2', false], ['3', false]] as const) {
    text = next;
    seen.push(await attempt(fails), fs.readFileSync('/data/shell/a.json', 'utf8'));
  }
  return { found, seen, reads };
}

// ---- Which starts go to a host.

interface LaunchSetting { hosts?: Array<'unnamed' | 'removed' | 'updating' | 'info-fails'>; probe?: HostAgentProbe['status']; noResolver?: boolean; detects?: { found: boolean; path: string | null; version: string | null } | string; requireRemote?: boolean; cli?: string | null; override?: string }
async function runLaunch(kind: 'agent' | 'shell' | 'cli', projectPath: string | null, cwd: string, setting: LaunchSetting): Promise<unknown> {
  const asked: unknown[] = [];
  const has = (what: NonNullable<LaunchSetting['hosts']>[number]): boolean => setting.hosts?.includes(what) ?? false;
  const answered = <Result>(name: string, result: Result) => async (hostId: string, ...rest: unknown[]): Promise<Result> => { asked.push([name, hostId, ...rest]); return result; };
  const resolver: RemoteLaunchResolver = createRemoteLaunchResolver({
    remoteOfProjectPath: (project) => (project === FOLDERS[PLATFORM_OF()].project ? { hostId: 'host-a', path: '/home/dev/api' } : null),
    hostInfo: async (hostId) => { asked.push(['hostInfo', hostId]); if (has('info-fails')) throw new Error('Lab box is not connected.'); return { home: '/home/dev', shellPath: '/usr/bin/fish', shellName: 'fish' }; },
    readFile: answered('readFile', { exists: true, content: '{}' }), jsonPatch: answered('jsonPatch', { applied: false as const, changed: false, reason: 'not-an-object' as const }) as never, writeFiles: answered('writeFiles', { written: 1, conflicts: ['/x'] }),
    removeFiles: answered('removeFiles', { removed: 2 }), pathPresence: answered('pathPresence', ['present' as const, 'absent' as const]), runCommand: answered('runCommand', { code: null, stdout: 'out', stderr: 'err', timedOut: true, error: 'spawn x ENOENT' }),
    homeMirror: (hostId) => path.join(FOLDERS[PLATFORM_OF()].mirror, hostId),
    probeAgent: async (hostId, cliName) => { asked.push(['probe', hostId, cliName]); return { status: setting.probe ?? 'found', version: null, detail: null }; },
    hostName: () => (has('unnamed') ? null : 'Lab box'), isHostRemoved: () => has('removed'), isHostUpdating: () => has('updating'),
  });
  const adapter = { name: 'claude', displayName: 'Claude Code', remoteCliName: setting.cli === undefined ? 'claude' : setting.cli ?? undefined, supportsWslCli: false, detect: async (override: string | null) => { asked.push(['detect', override]); if (typeof setting.detects === 'string') throw new Error(setting.detects); return setting.detects ?? { found: true, path: '/usr/bin/claude', version: '2.1.0' }; } };
  const withoutFiles = <Launch extends { place: { files?: unknown } } | null>(launch: Launch): unknown => (launch ? { ...launch, place: { ...launch.place, files: undefined } } : null);
  const work = async (): Promise<unknown> => {
    if (kind === 'shell') return resolver.resolveShell({ projectPath, cwd });
    if (kind === 'cli') {
      setRemoteLaunchResolver(setting.noResolver ? null : resolver);
      const cli = await resolveSpawnCli({ projectPath, cwd, adapter: adapter as never, cliPathOverride: setting.override ?? null, requireRemote: setting.requireRemote });
      return cli && { cliPath: cli.cliPath, onHost: cli.cliTarget?.kind ?? null, remote: cli.remoteLaunch?.remote ?? null, version: cli.version };
    }
    const launch = await resolver.resolve({ projectPath, cwd, adapter });
    const files = launch?.place.files;
    const answers = files ? [
      await files.readFile('/home/dev/a'), await files.jsonPatch({ path: '/home/dev/b', ops: [{ op: 'set', at: ['a'], value: 1 }, { op: 'setDefault', at: ['b'], value: [2] }, { op: 'addToArray', at: ['c', 'd'], value: 'x' }, { op: 'copyIfAbsent', from: ['a'], at: ['e'], fallback: [] }], lockDirectory: '/home/dev/b.lock' }),
      await files.writeFiles([{ path: '/x', content: 'c', mode: 384, expect: null, keepExistingMode: true }, { path: '/y', content: '' }]), await files.removeFiles(['/x', '/y'], { '/x': 'c' }), await files.pathPresence(['/x', '/y']),
      await files.runCommand({ file: 'claude', args: ['-p'], cwd: '/home/dev', env: { A: '1' }, stdin: 'in', stdinCloseAfterReplyId: 3, timeoutMs: 1500 }),
    ] : null;
    return launch && { launch: withoutFiles(launch), answers };
  };
  try {
    return { ...await outcomeOf(work()) as object, asked };
  } finally {
    setRemoteLaunchResolver(null);
  }
}

const FOLDERS = { linux: { project: '/data/shell', mirror: '/data/mirror' }, win32: { project: 'C:\\data\\shell', mirror: 'C:\\data\\mirror' } };
const PLATFORM_OF = (): 'linux' | 'win32' => (path.sep === '/' ? 'linux' : 'win32');
type Launch = [kind: 'agent' | 'shell' | 'cli', projectPath: string | null, cwd: string, setting: LaunchSetting];
const launches = (platform: 'linux' | 'win32'): Launch[] => {
  const { project } = FOLDERS[platform];
  const slash = platform === 'linux' ? '/' : '\\';
  const inside = [project, '.kangentic', 'worktrees', 'fix login'].join(slash);
  const outside = `${project}-copy`;
  const kinds = ['agent', 'shell', 'cli'] as const;
  return [
    ...kinds.flatMap((kind): Launch[] => [
      [kind, project, project, {}], [kind, project, inside, {}], [kind, project, outside, {}], [kind, project, `${inside}${slash}..${slash}..`, {}], [kind, null, 'x', {}], [kind, '', 'x', {}], [kind, `${project}2`, 'x', { cli: null }],
      [kind, project, project, { hosts: ['removed', 'updating'] }], [kind, project, project, { hosts: ['updating'] }], [kind, project, project, { hosts: ['removed', 'unnamed'] }], [kind, project, project, { hosts: ['updating', 'unnamed'] }], [kind, project, outside, { hosts: ['info-fails'] }], [kind, project, project, { hosts: ['info-fails'] }],
    ]),
    ['agent', project, project, { cli: null }], ['agent', project, project, { cli: '' }], ['agent', project, project, { probe: 'missing' }], ['agent', project, project, { probe: 'missing', hosts: ['unnamed'] }], ['agent', project, project, { probe: 'unknown' }], ['agent', project, project.toUpperCase(), {}],
    ...[{ noResolver: true }, { noResolver: true, requireRemote: true }, { noResolver: true, override: '/opt/claude' }, { noResolver: true, detects: { found: false, path: null, version: null } }, { noResolver: true, detects: { found: true, path: '', version: '1' } }, { noResolver: true, detects: { found: false, path: '/x', version: '1' } }, { noResolver: true, detects: 'no shell' }].map((setting): Launch => ['cli', project, project, setting]),
    ['cli', null, 'x', { requireRemote: true }],
  ];
};

const perPlatform = <Entry>(name: string, entry: (platform: 'linux' | 'win32') => Entry): Record<string, Entry> => Object.fromEntries((['linux', 'win32'] as const).map((platform) => [`${name}-${platform}`, entry(platform)]));
export const files = {
  ...perPlatform('host-file-sync', (platform) => ({ call: runSync, inputs: syncRuns.map(([git, steps]) => [FOLDERS[platform], git, steps]), files: {}, platform })),
  'host-file-pulls': { call: pullsOfPlaces, inputs: [[]], files: {}, platform: 'linux' as const },
  ...perPlatform('remote-launch', (platform) => ({ call: runLaunch, inputs: launches(platform), platform })),
};