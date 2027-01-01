// Runs the originals that start `ssh`, with programs that only a script plays. Nothing is ever started.
// `tests/ssh.rs` runs the port through the same steps.
import { EventEmitter } from 'node:events';
import { PassThrough } from 'node:stream';
import { mock } from 'node:test';
import { HostInstallError, installHost, type HostAsset } from '../../../../../src/main/remote/link/host-installer';
import { PortForwarder } from '../../../../../src/main/remote/link/port-forward';
import { openSshStream } from '../../../../../src/main/remote/link/ssh-connection';
import { createSshRunner, type SshRunOptions, type SshRunResult } from '../../../../../src/main/remote/link/ssh-run';
import { setOffMainCliSpawner, type CliChildProcess } from '../../../../../src/main/utility-process/off-main-cli';

const START_MS = 1_000_000;

/** What a program does. Bytes are hex, so half a character can be printed. */
export type ProgramStep =
  | { do: 'prints' | 'complains'; hex: string }
  | { do: 'outputEnds' }
  | { do: 'closes'; code: number | null; signal?: string }
  | { do: 'fails'; message: string }
  | { do: 'advance'; ms: number };

const hex = (text: string): string => Buffer.from(text).toString('hex');
export const prints = (text: string): ProgramStep => ({ do: 'prints', hex: hex(text) });
export const complains = (text: string): ProgramStep => ({ do: 'complains', hex: hex(text) });
export const closes = (code: number | null, signal?: string): ProgramStep => ({ do: 'closes', code, ...(signal ? { signal } : {}) });
const advance = (ms: number): { do: 'advance'; ms: number } => ({ do: 'advance', ms });

const settle = async (): Promise<void> => {
  for (let round = 0; round < 6; round += 1) await new Promise((resolve) => { setImmediate(resolve); });
};

/** Mocks the timers for the length of `work`, which passes time one millisecond at a time. */
async function onOneClock<T>(work: (pass: (ms: number) => Promise<void>, at: () => number) => Promise<T>): Promise<T> {
  mock.timers.enable({ apis: ['setTimeout', 'setInterval', 'Date'], now: START_MS });
  // The mock takes 0 as no time at all, where Node waits a millisecond.
  const start = globalThis.setTimeout as unknown as (work: () => void, ms: number) => unknown;
  globalThis.setTimeout = ((work: () => void, ms: number) => start(work, Math.max(1, ms))) as never;
  const pass = async (ms: number): Promise<void> => {
    await settle();
    for (let passed = 0; passed < ms; passed += 1) {
      mock.timers.tick(1);
      await settle();
    }
  };
  try {
    return await work(pass, () => Date.now() - START_MS);
  } finally {
    mock.timers.reset();
  }
}

export async function runSshRun(config: { args: string[] }, command: string, options: SshRunOptions | null, steps: ProgramStep[]): Promise<unknown> {
  return onOneClock(async (pass, at) => {
    const seen: unknown[] = [];
    const output = (): EventEmitter & { resume(): void } => Object.assign(new EventEmitter(), { resume: () => undefined });
    const child = Object.assign(new EventEmitter(), {
      pid: undefined, exitCode: null, signalCode: null, stdout: output(), stderr: output(),
      stdin: Object.assign(new EventEmitter(), { write: () => true, end: (text?: string) => { seen.push({ input: text ?? null }); } }),
      kill: () => true,
      stopTree: (mode?: string) => { seen.push({ at: at(), stop: mode ?? null }); },
    }) as unknown as CliChildProcess;
    setOffMainCliSpawner((program, args, start) => {
      seen.push({ program, args, leadsGroup: start.detached, file: start.stdinFile ?? null });
      return child;
    });
    try {
      let answer: unknown = null;
      createSshRunner({ sshPath: '/usr/bin/ssh', args: config.args })(command, options ?? undefined).then(
        (result) => { answer = { at: at(), result }; },
        (error: Error) => { answer = { at: at(), error: error.message }; },
      );
      for (const step of steps) {
        if (step.do === 'prints') child.stdout.emit('data', Buffer.from(step.hex, 'hex'));
        else if (step.do === 'complains') child.stderr.emit('data', Buffer.from(step.hex, 'hex'));
        else if (step.do === 'closes') child.emit('close', step.code, step.signal ?? null);
        else if (step.do === 'fails') child.emit('error', new Error(step.message));
        await pass(step.do === 'advance' ? step.ms : 1);
      }
      return { seen, answer };
    } finally {
      setOffMainCliSpawner(null);
    }
  });
}

export type StreamStep = ProgramStep | { do: 'write'; text: string } | { do: 'end' | 'destroy' };

/** What comes out of the stream to a host, and what goes into its program. */
export async function runSshStream(args: string[], steps: StreamStep[]): Promise<unknown> {
  return onOneClock(async (pass) => {
    const came: unknown[] = [];
    const given: unknown[] = [];
    const stops: string[] = [];
    let started: unknown = null;
    let closed = false;
    const child = Object.assign(new EventEmitter(), {
      stdout: new PassThrough(), stderr: new PassThrough(), stdin: new PassThrough(), exitCode: null, signalCode: null, pid: 4000,
      kill: (signal: string) => {
        // The original also ends a program that is gone, which does nothing.
        if (!closed) stops.push(signal);
        return true;
      },
    });
    child.stdin.on('data', (chunk: Buffer) => given.push(chunk.toString('utf8')));
    child.stdin.on('end', () => given.push(null));
    const stream = openSshStream({
      sshPath: '/usr/bin/ssh', args, remoteCommand: 'the relay',
      spawnProcess: ((program: string, programArgs: string[]) => {
        started = { program, args: programArgs };
        return child;
      }) as never,
    });
    stream.on('data', (chunk: Buffer) => came.push({ data: chunk.toString('hex') }));
    stream.on('end', () => came.push('ended'));
    stream.on('error', (error: Error) => came.push({ failed: error.message }));
    stream.on('close', () => came.push('closed'));
    for (const step of steps) {
      switch (step.do) {
        case 'prints': child.stdout.write(Buffer.from(step.hex, 'hex')); break;
        case 'complains': child.stderr.write(Buffer.from(step.hex, 'hex')); break;
        case 'outputEnds': child.stdout.end(); break;
        case 'closes':
          closed = true;
          child.emit('close', step.code, step.signal ?? null);
          break;
        case 'fails': child.emit('error', new Error(step.message)); break;
        case 'write': stream.write(Buffer.from(step.text)); break;
        case 'end': stream.end(); break;
        case 'destroy': stream.destroy(); break;
        default:
      }
      await pass(step.do === 'advance' ? step.ms : 1);
    }
    return { started, came: [...came], given: [...given], stops: [...stops] };
  });
}

type Answers = Partial<Record<'probe' | 'present' | 'upload', Partial<SshRunResult>>>;

/** Installs on a host that answers with `answers`. A `prepare` of null is an asset with nothing to prepare. */
export async function runInstall(assets: Array<Omit<HostAsset, 'prepare'> & { prepare: string | null }>, one: boolean, answers: Answers, more: (error: HostInstallError) => object = () => ({})): Promise<unknown> {
  const runs: unknown[] = [];
  const given = assets.map(({ prepare, ...asset }): HostAsset => (prepare === null ? asset : {
    ...asset,
    prepare: async () => {
      runs.push({ prepared: asset.arch });
      if (prepare !== '') throw new Error(prepare);
    },
  }));
  const run = async (command: string, options?: SshRunOptions): Promise<SshRunResult> => {
    runs.push({ command, file: typeof options?.stdin === 'object' ? options.stdin.filePath : null, timeoutMs: options?.timeoutMs ?? null });
    const which = command.includes('uname -s') ? 'probe' : command.includes('cat > "$upload"') ? 'upload' : 'present';
    return { code: 0, stdout: which === 'probe' ? 'Linux\nx86_64\n/home/dev\nglibc 2.39\n' : '', stderr: '', ...answers[which] };
  };
  try {
    return { runs, installed: await installHost(run, one ? given[0] : given) };
  } catch (error) {
    if (!(error instanceof HostInstallError)) return { runs, error: (error as Error).message };
    return { runs, refused: { code: error.code, message: error.message, step: error.step, exitCode: error.exitCode, ...more(error) } };
  }
}

export type ForwardStep = { host?: string } & (
  | { do: 'addHost'; destination?: string }
  | { do: 'removeHost' | 'dispose' | 'list' }
  | { do: 'link'; state: string }
  | { do: 'ports'; ports: number[] }
  /** What listens on the host from now on. */
  | { do: 'listens'; ports: number[] }
  /** What the next request for the ports fails with, one after another. */
  | { do: 'refuses'; errors: Array<{ message: string; name?: string; code?: string }> }
  /** Requests for the ports wait until they are let through. */
  | { do: 'holdRequests' | 'holdProbes'; held: boolean }
  | { do: 'bind' | 'free'; port: number }
  | { do: 'refuseStart'; message: string }
  /** What the started program does, counted from 0. */
  | { do: 'program'; index: number; does: ProgramStep }
  | { do: 'advance'; ms: number }
);

/** A started program opens its port after `opensAfterMs`, unless it was ended before. */
export async function runForwards(setting: { opensAfterMs: number | null }, steps: ForwardStep[]): Promise<unknown> {
  return onOneClock(async (pass, at) => {
    const seen: unknown[] = [];
    const lists: unknown[] = [];
    let listening: number[] = [];
    const errors: Array<{ message: string; name?: string; code?: string }> = [];
    const bound = new Set<number>();
    const children: Array<EventEmitter & { stderr: PassThrough; over: boolean }> = [];
    const refusedStarts: string[] = [];
    const waits = { requests: { held: false, waiting: [] as Array<() => void> }, probes: { held: false, waiting: [] as Array<() => void> } };
    const wait = async (which: 'requests' | 'probes'): Promise<void> => {
      if (waits[which].held) await new Promise<void>((resolve) => { waits[which].waiting.push(resolve); });
    };
    const forwarder = new PortForwarder({
      requestListening: async (hostId) => {
        seen.push({ at: at(), asked: hostId });
        await wait('requests');
        const refused = errors.shift();
        if (refused) throw Object.assign(new Error(refused.message), refused);
        return [...listening];
      },
      spawnProcess: ((program: string, args: string[]) => {
        const refused = refusedStarts.shift();
        if (refused !== undefined) throw new Error(refused);
        seen.push({ at: at(), program, args });
        const child = Object.assign(new EventEmitter(), { stderr: new PassThrough(), over: false });
        children.push(child);
        if (setting.opensAfterMs !== null) setTimeout(() => { if (!child.over) bound.add(Number(args[args.indexOf('-L') + 1].split(':')[1])); }, setting.opensAfterMs);
        return child;
      }) as never,
      isLocalPortBound: async (port) => {
        await wait('probes');
        return bound.has(port);
      },
      stopProcess: (child, immediately) => {
        const index = children.indexOf(child as never);
        children[index].over = true;
        seen.push({ at: at(), stopped: index, immediately });
      },
      log: (line) => seen.push({ at: at(), log: line }),
      handledErrors: { report: (code, error) => { seen.push({ at: at(), code, error: (error as Error).message }); } },
    });
    for (const step of steps) {
      const host = step.host ?? 'the-first-host';
      switch (step.do) {
        case 'addHost': forwarder.addHost(host, { sshPath: '/usr/bin/ssh', args: ['-o', 'BatchMode=yes', '-i', '/keys/host', step.destination ?? 'dev@build-box'] }); break;
        case 'removeHost': forwarder.removeHost(host); break;
        case 'dispose': forwarder.dispose(); break;
        case 'list': lists.push({ at: at(), list: forwarder.list(host) }); break;
        case 'link': forwarder.linkState(host, step.state); break;
        case 'ports': forwarder.setPorts(host, step.ports); break;
        case 'listens': listening = step.ports; break;
        case 'refuses': errors.push(...step.errors); break;
        case 'refuseStart': refusedStarts.push(step.message); break;
        case 'bind': bound.add(step.port); break;
        case 'free': bound.delete(step.port); break;
        case 'holdRequests':
        case 'holdProbes': {
          const gate = waits[step.do === 'holdRequests' ? 'requests' : 'probes'];
          gate.held = step.held;
          if (!step.held) for (const go of gate.waiting.splice(0)) go();
          break;
        }
        case 'program': {
          const child = children[step.index];
          if (step.does.do === 'complains') child.stderr.write(Buffer.from(step.does.hex, 'hex'));
          else if (step.does.do === 'closes') { child.over = true; child.emit('close', step.does.code, step.does.signal ?? null); }
          else if (step.does.do === 'fails') { child.over = true; child.emit('error', new Error(step.does.message)); }
          break;
        }
        default:
      }
      await pass(step.do === 'advance' ? step.ms : 1);
    }
    return { seen: [...seen], lists: [...lists] };
  });
}

const PLAIN = { args: ['-o', 'BatchMode=yes', 'dev@lab'] };

export const RUN_SCRIPTS: Array<Parameters<typeof runSshRun>> = [
  [PLAIN, 'uname -s', null, [prints('Lin'), prints('ux\n'), complains('a warning'), closes(0)]],
  [PLAIN, 'read', { stdin: 'text in\n' }, [closes(3)]],
  [PLAIN, 'read', { stdin: '' }, [closes(null, 'SIGKILL')]],
  [PLAIN, 'cat > upload', { stdin: { filePath: '/mock/host.tar.gz' }, timeoutMs: 600_000 }, [closes(0)]],
  // A character in two pieces, and bytes that are none.
  [PLAIN, 'x', null, [{ do: 'prints', hex: 'c3' }, { do: 'complains', hex: 'ff' }, { do: 'prints', hex: 'a9e2' }, closes(0)]],
  // Too slow, and what it printed until it was gone.
  [PLAIN, 'sleep', { timeoutMs: 300 }, [advance(310), complains('partial'), prints('late'), closes(255)]],
  [PLAIN, 'sleep', { timeoutMs: 1500 }, [advance(1510), closes(0)]],
  [PLAIN, 'sleep', { timeoutMs: 2500 }, [advance(2400), closes(0), advance(200)]],
  [PLAIN, 'sleep', null, [advance(59_990), prints('x'), advance(20), closes(1)]],
  [PLAIN, 'x', null, [{ do: 'fails', message: 'spawn /usr/bin/ssh ENOENT' }, closes(null)]],
];

export const STREAM_SCRIPTS: Array<Parameters<typeof runSshStream>> = [
  [PLAIN.args, [prints('one'), { do: 'write', text: 'to the host' }, prints('two'), { do: 'destroy' }, closes(null, 'SIGKILL')]],
  [PLAIN.args, [complains('dev@lab: Permission denied (publickey).\n'), closes(255)]],
  [PLAIN.args, [prints('a'), complains('Connection reset'), { do: 'outputEnds' }, closes(255)]],
  [PLAIN.args, [closes(null, 'SIGTERM')]],
  [PLAIN.args, [complains('  \n'), closes(0)]],
  [PLAIN.args, [complains(`${'x'.repeat(4000)}${'y'.repeat(90)}`), complains('the end \u00e9'), closes(1)]],
  [PLAIN.args, [{ do: 'complains', hex: 'c3' }, { do: 'complains', hex: 'a9' }, closes(1)]],
  [PLAIN.args, [{ do: 'fails', message: 'spawn /usr/bin/ssh ENOENT' }, closes(null)]],
  [PLAIN.args, [{ do: 'outputEnds' }, advance(20)]],
  [PLAIN.args, [{ do: 'write', text: 'bye' }, { do: 'end' }, advance(20), prints('last')]],
];

const SHA = 'a'.repeat(64);
const asset = (over: Partial<HostAsset & { prepare: string | null }> = {}): Parameters<typeof runInstall>[0][number] => (
  { version: '0.52.0', sha256: SHA, arch: 'x64', filePath: '/mock/host-x64.tar.gz', prepare: null, ...over } as never
);
const ARM = asset({ arch: 'arm64', sha256: 'b'.repeat(64), filePath: '/mock/host-arm64.tar.gz', prepare: '' });
const probed = (stdout: string): Answers => ({ probe: { stdout } });

export const INSTALLS: Array<Parameters<typeof runInstall>> = [
  [[asset()], true, {}],
  [[asset({ prepare: '' }), ARM], false, {}],
  [[asset({ prepare: '' }), ARM], false, probed('Linux\naarch64\n/home/dev\nglibc 2.39\n')],
  [[asset()], true, { present: { stdout: `${SHA}\n` } }],
  [[asset()], true, { present: { stdout: `${'b'.repeat(64)}\n` } }],
  [[asset({ prepare: '' })], true, { present: { stdout: SHA, code: 1 } }],
  [[asset({ prepare: 'Could not download the host program.' })], true, {}],
  [[asset()], true, { ...probed("Linux\r\namd64\r\n/home/o'brien\r\nglibc 2.28\r\n") }],
  [[asset()], true, probed('Darwin\narm64\n/Users/dev\nnone\n')],
  [[asset()], true, probed('')],
  [[asset()], true, probed('FreeBSD')],
  [[asset()], true, probed('Linux\naarch64\n/home/dev\nglibc 2.39\n')],
  [[asset(), ARM], false, probed('Linux\nriscv64\n/home/dev\nglibc 2.39\n')],
  [[], false, probed('Linux\nx86_64\n/home/dev\nglibc 2.39\n')],
  ...['none', '', 'glibc 2.27', 'glibc 1.99', 'glibc 3.0', 'GNU libc 2.39', 'glibc  2.40.1', 'glibc 2'].map((libc): Parameters<typeof runInstall> => [[asset()], true, probed(`Linux\nx86_64\n/home/dev\n${libc}\n`)]),
  [[asset()], true, probed('Linux\nx86_64\nrelative\nglibc 2.39\n')],
  [[asset()], true, { probe: { code: 255, stderr: 'dev@lab: Permission denied (publickey).\n' } }],
  [[asset()], true, { probe: { code: null, stderr: ' ' } }],
  [[asset()], true, { upload: { code: 65, stderr: 'checksum mismatch: expected a, got c\n' } }],
  [[asset()], true, { upload: { code: 1, stderr: 'tar: Error is not recoverable\n' } }],
  [[asset()], true, { upload: { code: null } }],
  ...["1.0'; rm -rf ~; '", '', '-1', '1.0\n', '1.0-beta_2'].map((version): Parameters<typeof runInstall> => [[asset({ version })], true, {}]),
  ...['not a checksum', 'A'.repeat(64), `${SHA}\n`].map((sha256): Parameters<typeof runInstall> => [[asset(), { ...ARM, sha256 }], false, {}]),
];

/** What a refused install says of the host's CPU. An app that carries one program less than it should reads it. */
export const INSTALLS_BY_ARCH = {
  call: (...[assets, one, answers]: Parameters<typeof runInstall>) => runInstall(assets, one, answers, (error) => ({ hostArch: (error as { hostArch?: string | null }).hostArch })),
  inputs: [
    [[asset()], true, probed('Linux\naarch64\n/home/dev\nglibc 2.39\n')],
    [[ARM], true, probed('Linux\nx86_64\n/home/dev\nglibc 2.39\n')],
    [[asset(), ARM], false, probed('Linux\nriscv64\n/home/dev\nglibc 2.39\n')],
    [[asset()], true, probed('Linux\nx86_64\n/home/dev\nnone\n')],
    [[asset()], true, { upload: { code: 1, stderr: 'no space left' } }],
  ] as Array<Parameters<typeof runInstall>>,
};

const add: ForwardStep = { do: 'addHost' };
const up: ForwardStep = { do: 'link', state: 'connected' };
const list: ForwardStep = { do: 'list' };
const ports = (...wanted: number[]): ForwardStep => ({ do: 'ports', ports: wanted });
const listens = (...open: number[]): ForwardStep => ({ do: 'listens', ports: open });
const program = (index: number, does: ProgramStep): ForwardStep => ({ do: 'program', index, does });
const SOON = { opensAfterMs: 300 };

export const FORWARD_SCRIPTS: Array<Parameters<typeof runForwards>> = [
  // Asked again until the server listens, then until the port is open here, and not after that.
  [SOON, [add, ports(7300), up, advance(100), list, listens(7300), advance(2100), list, advance(600), list, advance(9000)]],
  // Nothing is asked while the link is down.
  [SOON, [add, listens(7300), ports(7300), advance(5000), up, advance(500), list, { do: 'link', state: 'reconnecting' }, list, ports(7300, 7301), advance(3000), list, up, advance(500)]],
  // Wanted before the host was there, with ports that are none, out of order and twice.
  [SOON, [ports(7301, 7300, 0, 7300), listens(7300, 7301), add, up, list, advance(1000), list, { do: 'addHost', destination: 'dev@elsewhere' }, ports(7300, 7302), listens(7302), advance(1000), list]],
  // Someone holds the port here. The wait grows.
  [SOON, [add, { do: 'bind', port: 7300 }, listens(7300), ports(7300), up, advance(100), list, advance(14_100), list, { do: 'free', port: 7300 }, advance(16_100), list]],
  [SOON, [add, { do: 'bind', port: 7300 }, listens(7300), ports(7300), up, advance(100_000)]],
  // ssh says why it ended, or its end does.
  [SOON, [add, listens(7300), ports(7300), up, advance(100), program(0, complains('bind: Address in use\n')), program(0, closes(255)), list, advance(2500), list, { do: 'free', port: 7300 }, program(1, closes(null, 'SIGTERM')), list, advance(2050), program(2, { do: 'fails', message: 'spawn /usr/bin/ssh ENOENT' }), program(2, closes(-2)), list]],
  [SOON, [add, listens(7300), ports(7300), up, advance(100), program(0, complains(`${'x'.repeat(2000)}${'y'.repeat(60)}`)), program(0, complains(' the end')), program(0, closes(1)), list]],
  // A forward that worked starts over with the short wait.
  [SOON, [add, listens(7300), ports(7300), up, advance(100), program(0, closes(1)), advance(3000), list, { do: 'free', port: 7300 }, program(1, closes(0)), list, advance(2100), list, advance(600), list]],
  [{ opensAfterMs: null }, [add, listens(7300), ports(7300), up, advance(100), program(0, closes(1)), advance(2100), program(1, closes(1)), advance(4100), program(2, closes(1)), advance(8100), list]],
  // It never opens the port.
  [{ opensAfterMs: null }, [add, listens(7300), ports(7300), up, advance(15_000), list, advance(500), list, program(0, closes(null, 'SIGTERM')), advance(2500), list]],
  [SOON, [add, { do: 'refuseStart', message: 'spawn EINVAL' }, listens(7300), ports(7300), up, advance(100), list, advance(3000), list]],
  // A port no longer wanted, a host removed, and the end.
  [SOON, [add, listens(7300, 7301), ports(7300, 7301), up, advance(1000), ports(7301), list, program(0, closes(143)), advance(5000), list]],
  [SOON, [add, listens(7300), ports(7300), up, advance(100), { do: 'removeHost' }, list, advance(1000), add, up, advance(100), list, { do: 'removeHost' }, { do: 'removeHost' }]],
  [SOON, [add, { do: 'addHost', host: 'second' }, listens(7300, 7301), ports(7300), { do: 'ports', host: 'second', ports: [7301] }, up, { do: 'link', host: 'second', state: 'connected' }, advance(1000), { do: 'dispose' }, list, advance(3000), add, up, advance(1000), list]],
  // Dropped while its port is looked at.
  [SOON, [add, listens(7300, 7301), { do: 'holdProbes', held: true }, ports(7300, 7301), up, advance(50), ports(7300), { do: 'holdProbes', held: false }, advance(50), list]],
  [SOON, [add, listens(7300), { do: 'holdProbes', held: true }, ports(7300), up, advance(50), { do: 'removeHost' }, add, ports(7300), up, { do: 'holdProbes', held: false }, advance(3000), list]],
  [SOON, [add, listens(7300), ports(7300), up, advance(100), { do: 'holdProbes', held: true }, advance(200), program(0, closes(1)), { do: 'holdProbes', held: false }, advance(50), list]],
  // The host does not answer: a dropped link is no error to report, another is.
  [SOON, [add, { do: 'refuses', errors: [{ message: 'the link stopped', name: 'HostRequestUnansweredError', code: 'HOST_LINK_STOPPED' }, { message: 'this host is not connected', name: 'HostUnreachableError' }, { message: 'odd' }] }, listens(7300), ports(7300), up, advance(7000), list]],
  [SOON, [add, { do: 'holdRequests', held: true }, listens(7300), ports(7300), up, advance(3000), ports(7300, 7301), up, { do: 'removeHost' }, add, ports(7300), up, advance(100), { do: 'holdRequests', held: false }, advance(3000), list]],
  [SOON, [up, list, { do: 'removeHost' }, { do: 'dispose' }]],
];
