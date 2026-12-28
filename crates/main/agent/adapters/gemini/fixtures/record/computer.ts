import { EventEmitter } from 'node:events';
import fs from 'node:fs';
import os from 'node:os';
import type { CliPlace } from '../../../../../../../src/main/agent/shared/cli-target';
import { resetWslDistroCacheForTests } from '../../../../../../../src/main/agent/shared/wsl-distro';
import { WslHookInbox } from '../../../../../../../src/main/pty/readers/wsl-hook-inbox';
import { setOffMainCliSpawner } from '../../../../../../../src/main/utility-process/off-main-cli';
import { setOffMainExecutor } from '../../../../../../../src/main/utility-process/off-main-exec';

/** What the recorder's computer lacks: a home folder, variables, files that can be opened, and programs. */

export const linux = 'linux' as const;
export const windows = 'win32' as const;
export const mac = 'darwin' as const;
export const each = <Value>(values: Value[]): [Value][] => values.map((value) => [value]);

interface RecordedFiles { files: Map<string, Buffer>; folders: Set<string> }
export const memory = () => (globalThis as unknown as { portRecordFiles: RecordedFiles }).portRecordFiles;

export const JANUARY = 1_767_225_600_000;
/** An original that keeps what it read knows a file by its time and size, so every call has a time of its own. */
let calls = 0;
/** `fileTime` in place of a time of its own, for a call that answers with one. */
export interface Computer { env?: Record<string, string>; fileTime?: number }

/** The file as `open` hands it out, and with its bytes as `openSync` does. */
const openInMemory = (file: string) => {
  const bytes = memory().files.get(file.replaceAll('\\', '/'));
  if (!bytes) throw Object.assign(new Error(`ENOENT: no such file or directory, open '${file}'`), { code: 'ENOENT' });
  return Object.assign(Promise.resolve({
    stat: async () => ({ size: bytes.length }),
    read: async (buffer: Buffer, offset: number, length: number, position: number) => ({ bytesRead: bytes.copy(buffer, offset, position, position + length) }),
    readFile: async (encoding: BufferEncoding) => bytes.toString(encoding),
    close: async () => undefined,
  }), { bytes });
};
/** `readSync` and `closeSync` of such a file. */
const readInMemory = (file: { bytes: Buffer }, buffer: Buffer, offset: number, length: number, position: number) => file.bytes.copy(buffer, offset, position, position + length);
/** `mkdtemp`, whose six random characters are always the same. */
const folderInMemory = async (prefix: string) => {
  const folder = `${prefix}000001`;
  memory().folders.add(folder.replaceAll('\\', '/'));
  return folder;
};
/** With the number a `stat` has for a file. */
const diskCalls = { open: openInMemory, read: readInMemory, close: () => undefined, mkdtemp: folderInMemory, ino: 1 };

export const homeOf = (platform: string) => (platform === 'win32' ? 'C:\\Users\\dev' : '/home/dev');
const tempOf = (platform: string) => (platform === 'win32' ? 'C:\\Users\\dev\\Temp' : '/tmp');

/** Runs the call on such a computer, and takes everything back after it. */
export const on = <Values extends unknown[], Result>(call: (...values: Values) => Result | Promise<Result>, { env = {}, fileTime }: Computer = {}) => async (...values: Values): Promise<Result> => {
  const { homedir, tmpdir } = os;
  const utc = Date.UTC;
  const variables = Object.keys(env);
  // A recording without files refuses even a look at the disk.
  const realpath = (memory() ? fs.realpathSync : {}) as unknown as { native?: (path: string) => string };
  const { native } = realpath;
  calls += 1;
  const time = fileTime ?? JANUARY + calls;
  os.homedir = () => homeOf(process.platform);
  os.tmpdir = () => tempOf(process.platform);
  Object.assign(process.env, env);
  // The recorder's disk asks for this day when it wants the time of a file.
  Date.UTC = (...parts: Parameters<typeof utc>) => (parts.join() === '2026,0,1' ? time : utc(...parts));
  realpath.native = (path) => fs.realpathSync(path) as string;
  for (const [name, value] of Object.entries(diskCalls)) Object.defineProperty(Object.prototype, name, { configurable: true, writable: true, value });
  try {
    return await call(...values);
  } finally {
    for (const name of Object.keys(diskCalls)) Reflect.deleteProperty(Object.prototype, name);
    realpath.native = native;
    Date.UTC = utc;
    for (const name of variables) delete process.env[name];
    Object.assign(os, { homedir, tmpdir });
  }
};

const facts = (networkingMode: string, env: Record<string, string>) => ({ distro: 'Ubuntu', homeLinux: '/home/dev', homeUnc: '\\\\wsl.localhost\\Ubuntu\\home\\dev', uncRoot: '\\\\wsl.localhost\\Ubuntu', interactivePath: '/usr/bin', env, networkingMode });
export const wsl = (env: Record<string, string> = {}): CliPlace => ({ kind: 'wsl', distro: 'Ubuntu', facts: facts('nat', env) } as CliPlace);
export const ssh: CliPlace = { kind: 'ssh', hostId: 'host-1', home: '/home/dev', shellName: 'bash', localHome: 'C:\\hosts\\host-1\\home', roots: [{ local: 'C:\\shop', host: '/home/dev/shop' }] };

/** The answers of programs, each from the run that is asked for. Every run is noted. */
export type Answer = { stdout: string; stderr?: string } | { exitCode: number; stderr?: string } | { missing: true } | { timedOut: true };
export interface Request { command?: string; file?: string; args?: string[]; options: { cwd?: string; timeout?: number; maxBuffer?: number; windowsHide?: boolean } }
const reply = (answer: Answer) => {
  if ('stdout' in answer) return { ok: true, stdout: answer.stdout, stderr: answer.stderr ?? '' };
  if ('missing' in answer) return { ok: false, error: { message: 'spawn ENOENT', code: 'ENOENT', killed: false, signal: null, stdout: '', stderr: '' } };
  if ('timedOut' in answer) return { ok: false, error: { message: 'Command failed', killed: true, signal: 'SIGTERM', stdout: '', stderr: '' } };
  return { ok: false, error: { message: 'Command failed', exitCode: answer.exitCode, killed: false, signal: null, stdout: '', stderr: answer.stderr ?? '' } };
};
export const withPrograms = async <Result>(answer: (request: Request) => Answer, work: () => Promise<Result>): Promise<{ result: Result; asked: unknown[] }> => {
  const asked: unknown[] = [];
  setOffMainExecutor((async (request: Request) => {
    const { cwd = null, timeout = null, maxBuffer = null, windowsHide = null } = request.options;
    asked.push({ run: request.command ?? [request.file, ...(request.args ?? [])], cwd, timeout, maxBuffer, windowsHide });
    return reply(answer(request));
  }) as unknown as Parameters<typeof setOffMainExecutor>[0]);
  try {
    return { result: await work(), asked };
  } finally {
    setOffMainExecutor(null);
  }
};

/** What `wsl.exe` tells of the distro of `wsl()`. */
const distroSays = (request: Request): Answer => ({ stdout: (request.args ?? []).length === 6 ? '__KANGENTIC_ENV_BEGIN__\nPATH=/usr/bin\nHOME=/home/dev\n__KANGENTIC_ENV_END__\n' : '\\\\wsl.localhost\\Ubuntu\\home\\dev\n\\\\wsl.localhost\\Ubuntu\\\nnat\n' });
/** Runs the work where that distro answers for itself, for a CLI whose path is in it. Other programs answer with `other`. `relays` is what became of the inboxes of runs. */
export const besideDistro = async <Result>(work: () => Promise<Result>, other: (request: Request) => Answer = () => ({ missing: true })): Promise<{ result: Result; asked: unknown[]; relays: string[] }> => {
  const { start, close } = WslHookInbox.prototype;
  const { SystemRoot } = process.env;
  const relays: string[] = [];
  WslHookInbox.prototype.start = function (this: WslHookInbox) {
    const { sessionDirectory, eventsOutputPath } = (this as unknown as { options: { sessionDirectory: string; eventsOutputPath: string } }).options;
    relays.push(`start ${sessionDirectory} ${eventsOutputPath}`);
  };
  WslHookInbox.prototype.close = () => { relays.push('close'); };
  resetWslDistroCacheForTests();
  process.env.SystemRoot = 'C:\\Windows';
  try {
    const { result, asked } = await withPrograms((request) => (request.args?.includes('sh') ? distroSays(request) : other(request)), work);
    return { result, asked: asked.filter((run) => !JSON.stringify(run).includes('"sh"')), relays };
  } finally {
    Object.assign(WslHookInbox.prototype, { start, close });
    if (SystemRoot === undefined) delete process.env.SystemRoot;
    else process.env.SystemRoot = SystemRoot;
  }
};

/** A CLI that prints this once and ends. */
export interface Printed { stdout?: string; stderr?: string; code?: number }
/** `atStart` is asked for more to note about a run while it works. The app's own variables of the run are its second argument. */
export const withCli = async <Result>(printed: Printed, work: () => Promise<Result>, atStart?: (args: string[], own: Record<string, string>) => object): Promise<{ result: Result; started: unknown[] }> => {
  const started: unknown[] = [];
  setOffMainCliSpawner(((command: string, args: string[], options: { cwd: string; shell: boolean; env?: NodeJS.ProcessEnv }) => {
    const stdin: string[] = [];
    const child = Object.assign(new EventEmitter(), {
      exitCode: null, signalCode: null, stdout: new EventEmitter(), stderr: new EventEmitter(), kill: () => true, stopTree: () => undefined,
      stdin: Object.assign(new EventEmitter(), { write: (text: string) => { stdin.push(text); return true; }, end: (text?: string) => { if (text !== undefined) stdin.push(text); } }),
    });
    started.push({ command, args, cwd: options.cwd, shell: options.shell, stdin, ...atStart?.(args, Object.fromEntries(Object.entries(options.env ?? {}).filter(([name]) => name.startsWith('KANGENTIC_'))) as Record<string, string>) });
    setImmediate(() => {
      if (printed.stdout) child.stdout.emit('data', Buffer.from(printed.stdout));
      if (printed.stderr) child.stderr.emit('data', Buffer.from(printed.stderr));
      child.emit('exit', printed.code ?? 0, null);
      child.emit('close', printed.code ?? 0, null);
    });
    return child;
  }) as unknown as Parameters<typeof setOffMainCliSpawner>[0]);
  try {
    return { result: await work(), started };
  } finally {
    setOffMainCliSpawner(null);
  }
};

/** The answer of the work, when it has one, with every line it logged. */
export const logging = async <Result>(work: () => Result | Promise<Result>) => {
  const { warn, error } = console;
  const lines: string[] = [];
  console.warn = console.error = (...values: unknown[]) => { lines.push(values.map((value) => (value instanceof Error ? value.message : String(value))).join(' ')); };
  try {
    const result = await work();
    return { ...(result === undefined ? {} : { result }), lines };
  } finally {
    Object.assign(console, { warn, error });
  }
};

/** The answer of the work, and how long it slept. No sleep takes any time here. */
export const waiting = async <Result>(work: () => Promise<Result>): Promise<{ result: Result; waits: number[] }> => {
  const { setTimeout } = globalThis;
  const waits: number[] = [];
  globalThis.setTimeout = ((resume: () => void, wait: number) => { waits.push(wait); setImmediate(resume); }) as unknown as typeof setTimeout;
  try {
    return { result: await work(), waits };
  } finally {
    globalThis.setTimeout = setTimeout;
  }
};
