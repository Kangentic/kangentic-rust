import path from 'node:path';
import { mock } from 'node:test';
import type { SshCliPlace } from '../../../../../src/main/agent/shared/cli-target';
import { remoteRelayReporter } from '../../../../../src/main/remote/remote-report';
import { nextSnapshotDelayMs, readSnapshotAnswer, RemoteSessionRelay, type RemoteSessionFiles, type RemoteSessionRegistration, type RemoteTranscriptSource } from '../../../../../src/main/remote/remote-session-relay';
import type { HostCommandRequest, HostFileWrite } from '../../../../../src/main/remote/protocol/messages';
import type { RemoteTranscriptFile } from '../../../../../src/shared/types';
import { answersInTurn, describeError, outcomeOf, settle, sumOf, type AnswerStep } from './host-access';

// ---- The files of sessions on hosts, step by step. A path of this computer that starts with `~/` is in the
// mirror of the host's home, one with `/` elsewhere, and any other in the project's folder.

type Method = keyof RemoteSessionFiles;
type FileSpec = string | { directory: string; depth: number; fileName: string; localPath: string };
interface Transcripts {
  /** `{id}` stands for the agent's session. */
  files?: FileSpec[];
  index?: { path: string; folder: string };
  /** Where an export goes. `asks` runs a program on the host first, and `none` has nothing to export. */
  exports?: { localPath: string; asks?: string[]; none?: boolean };
}
interface Registering {
  session: string;
  host?: string;
  extra?: string[];
  launcher?: { filePath: string; contents?: string };
  files?: FileSpec[];
  id?: string;
  transcripts?: Transcripts;
  seed?: { source: string; target: string };
  reattach?: boolean;
}
type RelayStep = { together?: boolean } & (
  | { do: 'here'; path: string; text: string | null; times?: number }
  /** Deletes a folder, so that a recording does not hold every file in it. */
  | { do: 'empty'; path: string }
  /** Later writes to this path fail, or work again. */
  | { do: 'refuse' | 'allow'; path: string }
  /** Nothing can remove this file any more. */
  | { do: 'keep'; path: string }
  | ({ do: 'register'; as: string } & Registering)
  | { do: 'release' | 'settled'; as: string; session: string }
  | { do: 'id'; session: string; id: string }
  | { do: 'hook'; session: string; folder: 'inbox' | 'requests' | 'status'; name: string; content: string; claim?: boolean; times?: number }
  | { do: 'chunk'; session: string; key: string; offset?: number; text: string; size?: number; reset?: boolean }
  | { do: 'dispose' }
  | AnswerStep<Method>
  | { do: 'advance'; ms: number }
);

const START_MS = 1_000_000;
const DEFAULTS: Partial<Record<Method, unknown>> = {
  watchFiles: { watching: true, sizes: {}, searching: true, restarts: true },
  runCommand: { code: 0, stdout: 'replaced 10\n', stderr: '', timedOut: false },
};
const shown = (text: string): unknown => (text.length > 300 ? [text.length, sumOf(Buffer.from(text))] : text);

// The recorder's files in memory have no open files. Its stand-in looks a call up in a plain object, so for the
// length of one run these five are found on the prototype.
interface Opened { file: string }
const memory = (): Map<string, Buffer> => (globalThis as unknown as { portRecordFiles: { files: Map<string, Buffer> } }).portRecordFiles.files;
const keyOf = (file: string): string => file.replaceAll('\\', '/');
const openFiles: Record<string, (...values: never[]) => unknown> = {
  open: (file: string, flags: string): Opened => {
    if (!memory().has(keyOf(file))) {
      if (flags !== 'w+') throw Object.assign(new Error(`ENOENT: no such file or directory, open '${file}'`), { code: 'ENOENT', syscall: 'open' });
      memory().set(keyOf(file), Buffer.alloc(0));
    }
    memory().set(keyOf(file), memory().get(keyOf(file))!);
    return { file: keyOf(file) };
  },
  fstat: ({ file }: Opened) => ({ size: memory().get(file)!.length }),
  ftruncate: ({ file }: Opened) => { memory().set(file, Buffer.alloc(0)); },
  write: ({ file }: Opened, bytes: Buffer, _start: number, length: number, offset: number) => {
    const before = memory().get(file)!;
    const after = Buffer.alloc(Math.max(before.length, offset + length));
    before.copy(after);
    bytes.copy(after, offset);
    memory().set(file, after);
  },
  close: () => undefined,
};

async function runRelay(folders: { project: string; mirror: string }, steps: RelayStep[]): Promise<unknown> {
  mock.timers.enable({ apis: ['setTimeout', 'setInterval', 'Date'], now: START_MS });
  for (const [name, call] of Object.entries(openFiles)) Object.defineProperty(Object.prototype, name, { value: call, configurable: true, writable: true, enumerable: false });
  const { report } = remoteRelayReporter;
  const calls: unknown[] = [];
  const told: unknown[] = [];
  const answers: unknown[] = [];
  // Apart from the other answers: a release and its readers end in the same instant.
  const readers: unknown[] = [];
  // The words of a failed swap hold the process id, and a refused write is this file's own.
  const reason = (text: string): string => text.replace(/(, rename|permission denied, open|permission denied, unlink) .*/, '$1');
  remoteRelayReporter.report = ((error: unknown, options: unknown) => { told.push({ report: [{ ...describeError(error), message: reason((error as Error).message) }, options] }); return false; }) as never;
  const refused = new Set<string>();
  const set = memory().set;
  memory().set = function (file: string, bytes: Buffer) {
    if (refused.has(file)) {
      const syscall = new Error().stack!.includes('rename') ? 'rename' : 'open';
      throw Object.assign(new Error(`EACCES: permission denied, ${syscall}${syscall === 'open' ? ` '${file}'` : ''}`), { code: 'EACCES', syscall });
    }
    return set.call(this, file, bytes);
  };
  const kept = new Set<string>();
  const remove = memory().delete;
  memory().delete = function (file: string) {
    if (kept.has(file)) throw Object.assign(new Error(`EACCES: permission denied, unlink '${file}'`), { code: 'EACCES', syscall: 'unlink' });
    return remove.call(this, file);
  };
  const turns = answersInTurn<Method>();
  const ask = async (method: Method, hostId: string, detail: unknown, usual: unknown): Promise<never> => {
    calls.push([method, hostId, detail]);
    return turns.ask(method, () => usual ?? DEFAULTS[method] ?? {});
  };
  const shownWrites = (files: HostFileWrite[]): unknown => files.map((file) => ({ ...file, content: shown(file.content) }));
  const shownRequest = ({ file, args, cwd, timeoutMs }: HostCommandRequest): unknown => ({ file, args: args.map(shown), cwd: cwd ?? null, timeoutMs });
  const files: RemoteSessionFiles = {
    writeFiles: (hostId, writes, directories) => ask('writeFiles', hostId, [shownWrites(writes), directories ?? null], { written: writes.length }),
    writeFileRaw: (hostId, file, content, mode) => ask('writeFileRaw', hostId, [file, shown(content), mode], undefined),
    watchHooks: (hostId, session, directory, statusFile) => ask('watchHooks', hostId, [session, directory, statusFile], undefined),
    unwatchHooks: (hostId, session) => ask('unwatchHooks', hostId, session, undefined),
    watchFiles: (hostId, session, tailed, searches) => ask('watchFiles', hostId, [session, tailed, searches], undefined),
    unwatchFiles: (hostId, session) => ask('unwatchFiles', hostId, session, undefined),
    removeFiles: (hostId, paths, expect) => ask('removeFiles', hostId, [paths, expect ?? null], { removed: paths.length }),
    removeEmptyDirectories: (hostId, paths) => ask('removeEmptyDirectories', hostId, paths, undefined),
    runCommand: (hostId, request) => ask('runCommand', hostId, shownRequest(request), undefined),
  };
  const here = (file: string): string => {
    if (file.startsWith('/')) return path.join(path.dirname(folders.project), ...file.slice(1).split('/'));
    return file.startsWith('~/') ? path.join(folders.mirror, ...file.slice(2).split('/')) : path.join(folders.project, ...file.split('/'));
  };
  const fileOf = (spec: FileSpec, id = ''): RemoteTranscriptFile => {
    const at = (file: string): string => here(file.replaceAll('{id}', id));
    return typeof spec === 'string' ? at(spec) : { directory: at(spec.directory), depth: spec.depth, fileName: spec.fileName, localPath: at(spec.localPath) };
  };
  const sourceOf = ({ files: specs = [], index, exports }: Transcripts): RemoteTranscriptSource => ({
    files: (id) => specs.map((spec) => fileOf(spec, id)),
    ...(index ? { index: { path: here(index.path), folder: index.folder, sessionIdsIn: (text) => { told.push({ asked: text }); return text.split('\n').filter(Boolean); } } } : {}),
    ...(exports ? {
      snapshot: async (id, runProgram) => {
        if (exports.none) return null;
        if (exports.asks) {
          const [program, ...args] = exports.asks;
          const answer = await runProgram(program, args);
          told.push({ answered: answer });
          if (answer.code !== 0) return null;
        }
        return { file: 'agent', args: ['export', id], cwd: '/home/dev/app', localPath: fileOf(exports.localPath, id) as string };
      },
    } : {}),
  });
  const registrationOf = ({ session, host = 'host-1', extra, launcher, files: specs, id, transcripts, seed, reattach }: Registering): RemoteSessionRegistration => {
    const place: SshCliPlace = { kind: 'ssh', hostId: host, home: '/home/dev', shellName: 'sh', localHome: folders.mirror, roots: [{ local: folders.project, host: '/home/dev/app' }] };
    const localSessionDirectory = here(`.kangentic/sessions/${session}`);
    return {
      hostId: host, sessionId: session, place, localSessionDirectory, statusOutputPath: path.join(localSessionDirectory, 'status.json'),
      ...(extra ? { extraFiles: extra } : {}),
      ...(launcher ? { launcher } : {}),
      ...(specs ? { transcriptFiles: specs.map((spec) => fileOf(spec)) } : {}),
      ...(id === undefined ? {} : { agentSessionId: id }),
      ...(transcripts ? { transcripts: sourceOf(transcripts) } : {}),
      ...(seed ? { resumeSeed: { source: here(seed.source), target: here(seed.target) } } : {}),
      ...(reattach ? { reattach } : {}),
    };
  };
  const relay = new RemoteSessionRelay({ files, log: (line) => { told.push({ log: reason(line) }); } });
  relay.onSessionIdFound((session, id) => { told.push({ found: [session, id] }); });
  const answer = (as: string, work: Promise<unknown>): void => { void outcomeOf(work.then(() => 'done')).then((outcome) => { answers.push([as, outcome]); }); };
  const disk = (file: string): string => keyOf(here(file));
  try {
    for (const step of steps) {
      switch (step.do) {
        case 'here':
          if (step.text === null) memory().delete(disk(step.path));
          else memory().set(disk(step.path), Buffer.from(step.text.repeat(step.times ?? 1)));
          break;
        case 'empty':
          for (const file of [...memory().keys()]) if (file.startsWith(`${disk(step.path)}/`)) memory().delete(file);
          break;
        case 'refuse': refused.add(disk(step.path)); break;
        case 'allow': refused.delete(disk(step.path)); break;
        case 'keep': kept.add(disk(step.path)); break;
        case 'register': answer(step.as, relay.register(registrationOf(step))); break;
        case 'release': answer(step.as, relay.release(step.session)); break;
        case 'settled': {
          const settled = relay.transcriptSettled(step.session);
          if (settled) void settled.then(() => { readers.push(step.as); });
          else readers.push([step.as, null]);
          break;
        }
        case 'id': relay.setAgentSessionId(step.session, step.id); break;
        case 'hook':
          for (let index = 0; index < (step.times ?? 1); index += 1) {
            const name = step.times ? step.name.replace('#', String(index)) : step.name;
            relay.deliver({ type: 'hookFile', sessionId: step.session, folder: step.folder, name, content: step.content, ...(step.claim === undefined ? {} : { claim: step.claim }) } as never);
          }
          break;
        case 'chunk':
          relay.deliverChunk({ type: 'fileChunk', sessionId: step.session, key: step.key, offset: step.offset, reset: step.reset ?? false, ...(step.size === undefined ? {} : { size: step.size }), data: Buffer.from(step.text).toString('base64') } as never);
          break;
        case 'dispose': relay.dispose(); break;
        case 'answer': case 'hold': case 'unhold': case 'free': turns.take(step); break;
        case 'advance':
          for (let ms = 0; ms < step.ms; ms += 50) {
            mock.timers.tick(50);
            await settle();
          }
          break;
      }
      if (!step.together) await settle();
    }
    return { answers, readers, calls, told, has: ['s1', 's2'].map((session) => relay.has(session)) };
  } finally {
    relay.dispose();
    remoteRelayReporter.report = report;
    memory().set = set;
    memory().delete = remove;
    for (const name of Object.keys(openFiles)) delete (Object.prototype as unknown as Record<string, unknown>)[name];
    mock.timers.reset();
  }
}

const S1 = '.kangentic/sessions/s1';
const INBOX = '1700000000000000000-5.rec';
const REQUEST = '1700000000000000000-5.req';
const RESPONSE = '1700000000000000000-5.res';
const COPY = '~/.agent/abc.jsonl';
const INDEX = '~/.agent/index.jsonl';
const EXPORT = '~/.kangentic/transcripts/agent/{id}.json';
const EXPORT_COPY = '~/.kangentic/transcripts/agent/abc.json';
const LAUNCHER = '/home/dev/app/.kangentic/sessions/s1/launch.sh';
const SEARCH: FileSpec = { directory: '~/.codex/sessions', depth: 3, fileName: '^rollout-.*\\.jsonl$', localPath: '~/.codex/sessions/copy.jsonl' };

const settings: RelayStep = { do: 'here', path: `${S1}/settings.json`, text: '{"version":1}' };
const register = (extra: Partial<Registering> = {}): RelayStep => ({ do: 'register', as: 'register s1', session: 's1', ...extra });
const release: RelayStep = { do: 'release', as: 'release s1', session: 's1' };
const advance = (ms: number): RelayStep => ({ do: 'advance', ms });
const chunk = (offset: number | undefined, text: string, size?: number, more: { key?: string; session?: string; reset?: boolean } = {}): RelayStep => ({ do: 'chunk', session: 's1', key: '0', ...(offset === undefined ? {} : { offset }), text, ...(size === undefined ? {} : { size }), ...more });
const hook = (folder: 'inbox' | 'requests' | 'status', name: string, claim?: boolean, more: { content?: string; times?: number; session?: string } = {}): RelayStep => ({ do: 'hook', session: 's1', folder, name, content: 'K1\nidle\n\n{}', ...(claim === undefined ? {} : { claim }), ...more });
const answered = (method: Method, value: unknown, always?: boolean): RelayStep => ({ do: 'answer', method, value, ...(always ? { always } : {}) });
const throwing = (method: Method, throws: string, always?: boolean): RelayStep => ({ do: 'answer', method, throws, ...(always ? { always } : {}) });
const hold = (method: Method): RelayStep => ({ do: 'hold', method });
const free: RelayStep = { do: 'free' };
const id = (named: string, session = 's1'): RelayStep => ({ do: 'id', session, id: named });
const together = (step: RelayStep): RelayStep => ({ ...step, together: true });
const exporting = (more: Partial<Transcripts['exports']> = {}): Partial<Registering> => ({ transcripts: { exports: { localPath: EXPORT, ...more } } });
const indexed = (files: FileSpec[] = [], folder = '/home/dev/app'): Partial<Registering> => ({ transcripts: { files, index: { path: INDEX, folder } } });
const responseAt = (name: string): string => `${S1}/wsl-hooks/responses/${name}`;
const unchanged = answered('runCommand', { code: 0, stdout: 'unchanged 10\n', stderr: '', timedOut: false }, true);

const RELAYS: RelayStep[][] = [
  // What an agent starts with, and what a release removes.
  [settings, { do: 'here', path: `${S1}/mcp.json`, text: '{}' }, { do: 'here', path: `${S1}/deep/er/prompt.txt`, text: 'p' }, { do: 'here', path: `${S1}/other/a.txt`, text: 'a' }, { do: 'here', path: `${S1}/wsl-hooks/hook.sh`, text: '#!/bin/sh\n' }, register({ extra: ['deep/er/prompt.txt', 'other/a.txt', 'missing.txt'] }), release],
  [register(), release, release],
  [settings, register({ extra: ['../out.txt'] })],
  [settings, register({ extra: ['/etc/passwd'] }), register()],
  [settings, throwing('writeFiles', 'the link is down'), register(), register()],
  [settings, throwing('watchHooks', 'the host could not watch the folder'), throwing('unwatchHooks', 'gone'), throwing('removeFiles', 'the link is down'), register()],
  [settings, throwing('watchHooks', 'the host could not watch the folder'), register({ reattach: true })],
  [settings, throwing('removeEmptyDirectories', 'the link is down'), throwing('unwatchHooks', 'gone'), register({ files: [COPY] }), throwing('unwatchFiles', 'no answer'), release],
  // The launcher.
  [settings, register({ launcher: { filePath: LAUNCHER, contents: 'agent --secret\n' } }), release],
  [settings, answered('writeFiles', { written: 1 }), throwing('writeFiles', 'the reply was lost'), register({ launcher: { filePath: LAUNCHER, contents: 'agent --secret\n' } })],
  [settings, answered('writeFiles', { written: 1 }), throwing('writeFiles', 'the reply was lost'), throwing('removeFiles', 'the host is out of reach'), register({ launcher: { filePath: LAUNCHER, contents: 'agent --secret\n' } })],
  [settings, answered('writeFiles', { written: 1 }), answered('writeFiles', { written: 0, conflicts: [LAUNCHER] }), register({ launcher: { filePath: LAUNCHER, contents: 'agent --secret\n' } })],
  [settings, throwing('watchHooks', 'the host could not watch the folder'), register({ launcher: { filePath: LAUNCHER, contents: 'agent --secret\n' } })],
  [settings, register({ launcher: { filePath: LAUNCHER }, reattach: true }), release],
  [settings, register({ launcher: { filePath: LAUNCHER } }), release],
  // Registers and releases that overlap.
  [settings, hold('writeFiles'), register(), release, free],
  [settings, hold('writeFiles'), register({ files: [COPY] }), release, free],
  [settings, hold('writeFiles'), register({ reattach: true, files: [COPY] }), release, free],
  [settings, hold('writeFiles'), register(), { do: 'here', path: `${S1}/settings.json`, text: '{"version":2}' }, register({ extra: ['b.txt'] }), free, free],
  [settings, hold('writeFiles'), register(), register(), release, free],
  [settings, hold('writeFiles'), register(), register(), free, release, free],
  [settings, hold('writeFiles'), together(register()), together(register()), register(), free],
  [settings, hold('writeFiles'), register(), { do: 'dispose' }, free, advance(200)],
  [settings, register(), hold('unwatchHooks'), together(release), together(release), register(), free],
  [settings, register(), hold('unwatchHooks'), together(register()), release, free],
  [settings, register(), register({ session: 's2', host: 'host-2' }), release, { do: 'dispose' }, hook('inbox', INBOX, true), chunk(0, 'x')],
  [release],
  // Hook records, requests and the status.
  [register(), hook('inbox', INBOX, true), hook('inbox', INBOX, true), advance(50), hook('inbox', INBOX, true), advance(50)],
  [register(), hook('inbox', INBOX, true), together(hook('inbox', '1700000000000000000-6.rec', true)), throwing('removeFiles', 'the link is down'), advance(50), advance(100), hook('inbox', '1700000000000000000-7.rec', true), advance(50)],
  [register(), hook('inbox', INBOX, true), release],
  [register(), hook('inbox', INBOX, true), hold('unwatchHooks'), release, hook('inbox', '1700000000000000000-6.rec', true), advance(50), free, advance(50)],
  [register(), hook('inbox', INBOX, true), hold('removeFiles'), release, hook('inbox', '1700000000000000000-6.rec', true), advance(50), free, free, advance(50)],
  [register(), hook('inbox', INBOX, true), { do: 'dispose' }, advance(50)],
  [register(), hook('inbox', INBOX), hook('requests', REQUEST), advance(100)],
  [register(), ...['../../x.rec', '1700000000000000000-5.req', '170000000000000000-5.rec', '1700000000000000000-.rec', '1700000000000000000-5.rec\n', 'x1700000000000000000-5.rec', '1700000000000000000-5xrec'].map((name) => hook('inbox', name, true)), hook('requests', INBOX), hook('status', 'other.json'), advance(50)],
  [register(), { do: 'refuse', path: `${S1}/wsl-hooks/inbox/${INBOX}` }, hook('inbox', INBOX, true), advance(100), { do: 'allow', path: `${S1}/wsl-hooks/inbox/${INBOX}` }, hook('inbox', INBOX, true), advance(50)],
  [register(), { do: 'refuse', path: `${S1}/wsl-hooks/signal` }, hook('inbox', INBOX, true), advance(50)],
  // It remembers 2,000 records. The first of 2,001 is stored again, and the last is not.
  [register(), hook('inbox', '1700000000000000000-#.rec', true, { times: 2_001 }), hook('inbox', '1700000000000000000-2000.rec', true), hook('inbox', '1700000000000000000-0.rec', true), { do: 'empty', path: `${S1}/wsl-hooks/inbox` }, { do: 'dispose' }],
  [register(), hook('requests', REQUEST, true)],
  [register(), answered('removeFiles', { removed: 0 }), hook('requests', REQUEST, true)],
  [register(), throwing('removeFiles', 'the link is down'), hook('requests', REQUEST, true)],
  [register(), hold('removeFiles'), hook('requests', REQUEST, true), { do: 'dispose' }, free],
  [register(), { do: 'refuse', path: `${S1}/wsl-hooks/requests/${REQUEST}` }, hook('requests', REQUEST, true)],
  [register(), hook('status', 'status.json', undefined, { content: '{"used":10}' }), hook('status', 'status.json', undefined, { content: '{"used":20}' })],
  [register(), { do: 'refuse', path: `${S1}/status.json` }, hook('status', 'status.json')],
  // Answers for the host.
  [register(), { do: 'here', path: responseAt(RESPONSE), text: '{"id":1}' }, { do: 'here', path: responseAt('1700000000000000000-10.res'), text: '{"id":2}' }, { do: 'here', path: responseAt('.x.tmp'), text: 'no' }, advance(100), advance(100)],
  [register(), { do: 'here', path: responseAt(RESPONSE), text: '界', times: 40_000 }, advance(100)],
  [register(), { do: 'here', path: responseAt(RESPONSE), text: '"', times: 50_000 }, advance(100)],
  [register(), { do: 'here', path: responseAt(RESPONSE), text: 'x', times: 99_998 }, advance(100), { do: 'here', path: responseAt(RESPONSE), text: 'x', times: 99_999 }, advance(100)],
  [register(), throwing('writeFiles', 'the link is down'), throwing('writeFiles', 'the link is down'), throwing('writeFiles', 'another'), { do: 'here', path: responseAt(RESPONSE), text: '{}' }, advance(400), throwing('writeFiles', 'another'), { do: 'here', path: responseAt(RESPONSE), text: '{}' }, advance(200)],
  [register(), hold('writeFiles'), { do: 'here', path: responseAt(RESPONSE), text: '{}' }, advance(300), free, advance(100)],
  // One that cannot be removed here goes out again and again, and the log says it once.
  [register(), { do: 'keep', path: responseAt(RESPONSE) }, { do: 'here', path: responseAt(RESPONSE), text: '{}' }, advance(300)],
  [register(), { do: 'here', path: responseAt(RESPONSE), text: '{}' }, release, advance(200)],
  [register(), { do: 'here', path: responseAt(RESPONSE), text: '{"id":7}\n', times: 130_000 }, advance(100)],
  [register(), { do: 'here', path: responseAt(RESPONSE), text: 'x', times: 1_100_000 }, advance(100)],
  // A file that grows.
  [register({ files: [COPY] }), chunk(0, 'abc'), chunk(3, 'def'), chunk(3, 'def'), chunk(0, 'z', undefined, { reset: true })],
  [{ do: 'here', path: COPY, text: 'an earlier and much longer conversation\n' }, register({ files: [COPY] }), chunk(0, 'short\n', 6), chunk(6, 'more\n', 11), chunk(0, 'short\n', 6)],
  [{ do: 'here', path: COPY, text: '{"n":1}\n{"n":1}\n' }, register({ files: [COPY] }), chunk(0, '{"n":1}\n', 24)],
  [register({ files: [COPY] }), chunk(0, 'abc'), chunk(3, 'X', undefined, { reset: true }), chunk(-1, 'X'), chunk(1.5, 'X'), chunk(10, 'X', 5), chunk(2 ** 53, 'X'), chunk(0, '', 0, { reset: true })],
  [register({ files: [COPY] }), chunk(0, 'abc', 9), chunk(6, 'ghi', 9), chunk(0, 'abc', 9), chunk(3, 'def', 9)],
  [register({ files: [COPY] }), chunk(5, 'late', 9)],
  [register({ files: [COPY] }), chunk(undefined, 'X', 9), chunk(0, 'abc', 9)],
  [answered('watchFiles', { watching: true, sizes: {} }), register({ files: [COPY] }), chunk(0, 'abc', 9), chunk(6, 'ghi', 9)],
  [register({ files: [COPY] }), { do: 'refuse', path: COPY }, chunk(0, 'abc', 9), { do: 'allow', path: COPY }, chunk(3, 'def', 9)],
  [register({ files: ['/elsewhere/abc.jsonl', COPY, `${S1}/state/events.jsonl`] }), chunk(0, 'x'), chunk(0, 'y', 1, { key: '1' }), chunk(0, 'z', 1, { key: '2' }), chunk(0, 'w', 1, { key: '9' }), chunk(0, 'v', 1, { session: 's9' })],
  [throwing('watchFiles', 'the answer was lost'), register({ files: [COPY] }), chunk(0, 'x')],
  [register({ files: [COPY], reattach: true }), chunk(0, 'x', 1, { key: String(START_MS) }), chunk(0, 'y', 1)],
  [hold('watchFiles'), throwing('watchFiles', 'the answer was lost'), register({ files: [COPY], transcripts: { files: ['~/.agent/{id}.jsonl'] } }), id('def'), free, free, chunk(0, 'x'), chunk(0, 'y', 1, { key: '1' })],
  // A file the host looks for.
  [register({ files: [SEARCH, COPY] }), chunk(0, 'x', 1)],
  [register({ files: [{ ...SEARCH, localPath: '/elsewhere/copy.jsonl' }, { ...SEARCH, directory: '/elsewhere' }] })],
  [answered('watchFiles', { watching: true, sizes: {} }, true), register({ files: [COPY, SEARCH], transcripts: { files: [SEARCH, '~/.agent/{id}.jsonl'] } }), id('abc'), id('def')],
  [answered('watchFiles', { watching: true, sizes: {} }, true), register({ transcripts: { files: [SEARCH, '~/.agent/{id}.jsonl'] } }), id('abc'), id('def')],
  // An id that comes later.
  [register(indexed(['~/.agent/{id}.jsonl'])), id('abc'), chunk(0, 'line\n', 5, { key: '1' }), id('abc'), id('def'), chunk(0, 'old', 3, { key: '1' }), chunk(0, 'new', 3, { key: '2' })],
  [register({ transcripts: { files: ['~/.agent/{id}.jsonl', '~/.agent/{id}.jsonl', '/elsewhere/{id}'] } }), together(id('abc')), id('def'), release, id('ghi')],
  [hold('writeFiles'), register({ transcripts: { files: ['~/.agent/{id}.jsonl'] } }), id('abc'), free],
  [hold('writeFiles'), register({ id: 'abc', transcripts: { files: ['~/.agent/{id}.jsonl'] } }), id('abc'), free],
  [register({ files: [COPY] }), id('abc'), id('')],
  [register(indexed(['~/.agent/{id}.jsonl'])), throwing('watchFiles', 'no answer'), id('abc'), chunk(0, 'noise\n', 6), chunk(0, 'line\n', 5, { key: '1' }), chunk(0, 'line\n', 5, { key: '2' })],
  [register({ transcripts: { files: ['~/.agent/{id}.jsonl'] } }), hold('watchFiles'), id('abc'), release, free, id('def')],
  // An index that names a session.
  [answered('watchFiles', { watching: true, sizes: { 0: 4 }, searching: true, restarts: true }), register(indexed()), chunk(0, 'old\n', 4), chunk(4, 'mine\n', 9)],
  [register(indexed()), register({ as: 'register s2', session: 's2', ...indexed() } as Partial<Registering>), chunk(0, 'new\n', 4)],
  [register(indexed([], '/a')), register({ as: 'register s2', session: 's2', id: 'theirs', ...indexed([], '/a') } as Partial<Registering>), chunk(0, 'theirs\nmine\n', 12)],
  [register(indexed([], '/a')), register({ as: 'register s2', session: 's2', ...indexed([], '/b') } as Partial<Registering>), chunk(0, 'mine\n', 5)],
  [register(indexed()), register({ as: 'register s2', session: 's2', host: 'host-2', ...indexed() } as Partial<Registering>), chunk(0, 'mine\n', 5), chunk(5, 'other\n', 11)],
  [answered('watchFiles', { watching: true }), register(indexed()), chunk(0, 'older\n', 6)],
  [answered('watchFiles', { watching: true, sizes: { 0: 2 } }), register(indexed()), chunk(0, 'older\nsessions\n', 15, { reset: true })],
  [register(indexed()), chunk(0, 'aa\n', 9), chunk(3, 'bb\n', 9), chunk(6, 'cc\n', 9)],
  [register(indexed()), chunk(0, 'aa\n')],
  [register({ id: 'known', ...indexed() }), chunk(0, 'aa\n', 3)],
  [register(indexed()), together(chunk(0, 'aa\n', 3)), together(chunk(3, 'bb\n', 6)), chunk(6, 'cc\n', 9)],
  [{ do: 'here', path: INDEX, text: 'a line another session already copied\n' }, register(indexed()), chunk(0, 'a ', 2)],
  // Exports.
  [register({ id: 'abc', ...exporting() }), advance(4_950), advance(50), chunk(0, '{"n":', 8), chunk(5, '1}\n', 8), chunk(0, '{"n":2,', 12, { reset: true }), advance(30_000)],
  [register(exporting()), advance(40_000), id('abc'), advance(5_000), chunk(0, '{}\n', 3), id('def'), advance(5_000), release],
  [register({ id: 'abc', ...exporting() }), release],
  [register({ id: 'abc', ...exporting() }), advance(5_000), { do: 'here', path: `${EXPORT_COPY}.part`, text: 'a much longer leftover' }, chunk(0, '{}\n', 3), chunk(0, '{"long":1}', 24), chunk(0, '{}\n', 3, { reset: true })],
  [unchanged, register({ id: 'abc', ...exporting() }), advance(5_000), chunk(0, 'whole\n', 6), chunk(0, 'aaaa', 12, { reset: true }), chunk(8, 'cccc', 12), chunk(0, 'replacement\n', 12, { reset: true })],
  [unchanged, register({ id: 'abc', ...exporting() }), advance(5_000), chunk(0, 'whole\n', 6), chunk(0, 'aaaa', 8, { reset: true }), { do: 'here', path: `${EXPORT_COPY}.part`, text: null }, chunk(4, 'bbbb', 8), chunk(4, 'bbbb', 8)],
  [register({ id: 'abc', ...exporting() }), advance(5_000), chunk(0, '{}\n'), chunk(0, '{}\n'), chunk(0, '', 0)],
  [register({ id: 'abc', ...exporting() }), advance(5_000), { do: 'refuse', path: EXPORT_COPY }, chunk(0, '{}\n', 3), { do: 'allow', path: EXPORT_COPY }, advance(30_000)],
  [register({ id: 'abc', ...exporting() }), advance(5_000), { do: 'refuse', path: EXPORT_COPY }, chunk(0, '{}\n', 3), id('def'), advance(5_000), chunk(0, '{}\n', 3, { key: '1' }), release],
  [register({ id: 'abc', ...exporting() }), advance(5_000), { do: 'refuse', path: EXPORT_COPY }, chunk(0, '{}\n', 3), { do: 'allow', path: EXPORT_COPY }, id('def'), advance(5_000)],
  [register({ id: 'abc', ...exporting() }), advance(5_000), { do: 'refuse', path: EXPORT_COPY }, chunk(0, '{}\n', 3), { do: 'allow', path: EXPORT_COPY }, release],
  [register({ id: 'abc', ...exporting() }), advance(5_000), chunk(0, 'old!', 12, { reset: true }), { do: 'refuse', path: `${EXPORT_COPY}.part` }, chunk(0, 'aaaa', 8, { reset: true }), { do: 'allow', path: `${EXPORT_COPY}.part` }, chunk(4, 'bbbb', 8)],
  [answered('runCommand', { code: 1, stdout: '', stderr: 'opening\nError: No session found \n', timedOut: false }, true), register({ id: 'abc', ...exporting() }), advance(65_000)],
  ...([{ code: null, stdout: '', stderr: 'x', timedOut: true }, { code: null, stdout: '', stderr: '', timedOut: false, error: 'could not start sh' }, { code: 72, stdout: '', stderr: ' \n', timedOut: false }, { code: null, stdout: '', stderr: '', timedOut: false }, { code: 0, stdout: 'nothing\n', stderr: '', timedOut: false }] as const).map((result): RelayStep[] => [answered('runCommand', result), register({ id: 'abc', ...exporting() }), advance(5_000)]),
  [throwing('runCommand', 'the host did not answer'), register({ id: 'abc', ...exporting() }), advance(35_000)],
  [answered('runCommand', { code: 0, stdout: 'replaced 8000000\n', stderr: '', timedOut: false }), register({ id: 'abc', ...exporting() }), advance(35_000), advance(10_000)],
  [throwing('watchFiles', 'no answer'), register({ id: 'abc', ...exporting() }), advance(35_000)],
  [register({ id: 'abc', ...exporting({ none: true }) }), advance(5_000), release],
  [register({ id: 'abc', ...exporting({ localPath: '/elsewhere/{id}.json' }) }), advance(5_000)],
  [answered('runCommand', { code: 0, stdout: '0.9\n', stderr: '', timedOut: false }), register({ id: 'abc', ...exporting({ asks: ['agent', '--version'] }) }), advance(5_000)],
  [answered('runCommand', { code: 127, stdout: '', stderr: '', timedOut: false }), register({ id: 'abc', ...exporting({ asks: ['agent', '--version'] }) }), advance(5_000)],
  [hold('runCommand'), register({ id: 'abc', ...exporting() }), advance(5_000), { do: 'dispose' }, free, advance(60_000)],
  [hold('runCommand'), register({ id: 'abc', ...exporting() }), advance(5_000), release, free, free],
  // A reader that waits for the last export.
  [register({ id: 'abc', ...exporting() }), { do: 'settled', as: 'reader', session: 's1' }, advance(29_950), advance(50), { do: 'settled', as: 'second', session: 's1' }, release, { do: 'settled', as: 'third', session: 's1' }],
  [register({ files: [COPY] }), { do: 'settled', as: 'reader', session: 's1' }],
  [register({ id: 'abc', ...exporting() }), { do: 'settled', as: 'reader', session: 's1' }, { do: 'dispose' }],
  // Two sessions of one conversation.
  [register({ id: 'abc', ...exporting() }), hold('unwatchHooks'), release, register({ as: 'register s2', session: 's2', id: 'abc', ...exporting() } as Partial<Registering>), advance(5_000), { do: 'unhold', method: 'unwatchHooks' }, free, advance(1_000)],
  [register({ id: 'abc', ...exporting() }), register({ as: 'register s2', session: 's2', id: 'abc', ...exporting() } as Partial<Registering>), release, { do: 'release', as: 'release s2', session: 's2' }],
  // A folder an earlier session left.
  [answered('runCommand', { code: 0, stdout: '', stderr: '', timedOut: false }), register({ seed: { source: '.kangentic/sessions/s0/state', target: `${S1}/state` } })],
  [answered('runCommand', { code: 71, stdout: '', stderr: 'the earlier session\'s folder is not on the host\n', timedOut: false }), register({ seed: { source: '.kangentic/sessions/s0/state', target: `${S1}/state` } })],
  [answered('runCommand', { code: null, stdout: '', stderr: '', timedOut: true }), register({ seed: { source: '.kangentic/sessions/s0/state', target: `${S1}/state` } })],
  [throwing('runCommand', 'the link is down'), register({ seed: { source: '.kangentic/sessions/s0/state', target: `${S1}/state` } })],
  [register({ seed: { source: '/elsewhere', target: `${S1}/state` } })],
];

const LINUX = { project: '/data/shell', mirror: '/data/mirror' };
const WINDOWS = { project: 'C:\\data\\shell', mirror: 'C:\\data\\mirror' };
export const relay = {
  'session-relay-linux': { call: runRelay, inputs: RELAYS.map((steps) => [LINUX, steps]), files: {}, platform: 'linux' },
  'session-relay-win32': { call: runRelay, inputs: RELAYS.map((steps) => [WINDOWS, steps]), files: {}, platform: 'win32' },
  'snapshot-answer': { call: readSnapshotAnswer, inputs: ['replaced 1024\n', 'unchanged 1024\n', 'a banner\nunchanged 7  \n', '', 'replaced\n', 'replaced x', ' replaced 1', 'replaced 1 2', 'replaced  5\r\nreplaced 6', 'replaced 99999999999999999999'].map((text) => [text]) },
  'snapshot-delay': { call: nextSnapshotDelayMs, inputs: [0, 1_000, 6_000_000, 6_000_001, 100_000_000].map((bytes) => [bytes]) },
};