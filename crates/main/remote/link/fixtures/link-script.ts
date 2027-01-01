// Runs the original link, alone or in a hub, against scripted hosts on an in-memory stream and one clock.
// A host is the original's endpoint and a script: what it says is written out here, never computed.
// `tests/link_script.rs` runs the port through the same steps.
import { mock } from 'node:test';
import { duplexPair, type Duplex } from 'node:stream';
import { LinkHub } from '../../../../../src/main/remote/link/link-hub';
import { RemoteLink, type RemoteLinkOptions } from '../../../../../src/main/remote/link/remote-link';
import { ResumeEndpoint } from '../../../../../src/main/remote/protocol/resume-endpoint';
import { splitMessage } from '../../../../../src/main/remote/protocol/message-parts';
import type { PtyHostTransport } from '../../../../../src/main/pty/host/pty-host-client';

const START_MS = 1_000_000;

export interface LinkSetting {
  /** The hosts are a hub's. Without it there is one link, to `host`. */
  hub?: boolean;
  initialDelayMs?: number;
  maxDelayMs?: number;
  requestTimeoutMs?: number;
  /** How much a host keeps for a resume. One byte keeps one frame. */
  hostKeepsBytes?: number;
}

interface Session { sessionId: string; ptyId: number }

/** `host` is left out for the one called `host`. */
export type Step = { host?: string } & (
  | { do: 'start' | 'stop' | 'redial' | 'shutdown' | 'removeHost' | 'shutdownHub' }
  | { do: 'addHost'; sessions?: Session[] }
  | { do: 'hold'; sessions: Session[] }
  | { do: 'rejoin' | 'adopt'; as: string; sessions: Session[] }
  | { do: 'post'; command: Record<string, unknown> }
  | { do: 'request'; as: string; method: string; params: Record<string, unknown>; timeoutMs?: number }
  | { do: 'helper'; as: string; method: string; params: Record<string, unknown>; raw?: string; timeoutMs?: number }
  /** A request whose params, or whose raw bytes, are this long. */
  | { do: 'large'; as: string; paramBytes: number; rawBytes: number }
  | { do: 'port' | 'closePort'; renderer: number }
  | { do: 'portMessage'; renderer: number; message: Record<string, unknown> }
  /** The host sends this. */
  | { do: 'say'; message: unknown; text?: string }
  | { do: 'say'; message: unknown; hex: string }
  /** What the host answers a snapshot with from now on, or `null` for no answer. */
  | { do: 'snapshot'; answer: Record<string, unknown> | null }
  /** Another program runs on the host from the next connection on. */
  | { do: 'restart'; startedAt: string | number | null }
  | { do: 'drop' }
  | { do: 'reach'; reachable: boolean }
  /** Dials wait until they are let through. */
  | { do: 'holdDials'; held: boolean }
  | { do: 'owns'; command?: Record<string, unknown>; method?: string; params?: Record<string, unknown> }
  | { do: 'look'; session: string }
  | { do: 'advance'; ms: number }
);

export const EMPTY = { ownerEpoch: 1, daemonPid: 100, daemonStartedAt: '2026-01-01T00:00:00.000Z', sessions: [] as unknown[] };

export async function runLinkScript(setting: LinkSetting, steps: Step[]): Promise<unknown> {
  const told: unknown[] = [];
  const answers: unknown[] = [];
  const ports: unknown[] = [];
  const heard: unknown[] = [];
  const at = (): number => Date.now() - START_MS;

  class Host {
    endpoint!: ResumeEndpoint;
    wire: Duplex | null = null;
    answer: Record<string, unknown> | null = EMPTY;
    reachable = true;
    dialsHeld = false;
    waiting: Array<() => void> = [];
    constructor(readonly name: string) { this.restart('first'); }
    restart(startedAt: string | number | null): void {
      const endpoint = new ResumeEndpoint({
        onMessage: (json, raw) => {
          const length = JSON.stringify(json).length;
          heard.push({ at: at(), host: this.name, json: length > 2000 ? length : json, ...(raw.length > 0 ? { raw: raw.length > 100 ? raw.length : raw.toString('utf8') } : {}) });
          const { id, method } = json as { id: number; method: string };
          if (method === 'snapshot' && this.answer) endpoint.send({ t: 'reply', id, ok: true, result: this.answer });
        },
        onAttached: () => undefined, onDetached: () => undefined, onGap: () => undefined, onError: () => undefined,
      }, { role: 'helper', protocol: { min: 1, max: 1 }, identity: { startedAt }, ...(setting.hostKeepsBytes ? { retainLimitBytes: setting.hostKeepsBytes } : {}) });
      this.endpoint = endpoint;
    }
    readonly connect = async (): Promise<Duplex> => {
      heard.push({ at: at(), host: this.name, dialed: true });
      if (this.dialsHeld) await new Promise<void>((resolve) => { this.waiting.push(resolve); });
      if (!this.reachable) throw new Error('the host is out of reach');
      const [linkSide, hostSide] = duplexPair();
      linkSide.on('close', () => hostSide.destroy());
      hostSide.on('close', () => linkSide.destroy());
      this.endpoint.attach(hostSide);
      this.wire = linkSide;
      return linkSide;
    };
    options(): RemoteLinkOptions {
      return {
        identity: { installId: 'install-a', bootId: 'boot-1', label: 'a test computer' },
        connect: this.connect,
        reconnect: { initialDelayMs: setting.initialDelayMs ?? 100, maxDelayMs: setting.maxDelayMs ?? 400 },
        ...(setting.requestTimeoutMs === undefined ? {} : { requestTimeoutMs: setting.requestTimeoutMs }),
        log: (line) => told.push({ at: at(), host: this.name, log: line }),
      };
    }
  }

  mock.timers.enable({ apis: ['setTimeout', 'setInterval', 'Date'], now: START_MS });
  // Real, because only the timers are mocked: what crosses the stream and every promise has settled after them.
  const settle = async (): Promise<void> => {
    for (let round = 0; round < 6; round += 1) await new Promise((resolve) => { setImmediate(resolve); });
  };
  const hosts = new Map<string, Host>();
  const hostOf = (name = 'host'): Host => {
    const host = hosts.get(name) ?? new Host(name);
    hosts.set(name, host);
    return host;
  };
  const hub = setting.hub ? new LinkHub() : null;
  const only = hub ? null : new RemoteLink(hostOf().options());
  const linkOf = (name = 'host'): RemoteLink => {
    const link = only ?? hub?.linkOf(name);
    if (!link) throw new Error(`no link to ${name}`);
    return link;
  };
  const transport: PtyHostTransport = hub ?? only!;
  transport.setEventListener((event) => {
    // The port's errors have no stack.
    if (event.type === 'handledError') delete (event.error as { stack?: string }).stack;
    told.push({ at: at(), event });
  });
  hub?.setSessionEndedListener((ended) => { told.push({ at: at(), ended }); });
  only?.setHandlers({
    onStateChanged: (state, detail) => told.push({ at: at(), state, detail }),
    onGap: (gap) => told.push({ at: at(), gap }),
    onSessionsLost: (lost) => told.push({ at: at(), lost }),
    onAdoptable: (adoptable) => told.push({ at: at(), adoptable }),
    onSnapshot: (snapshot) => told.push({ at: at(), snapshot }),
  });
  const watch = (as: string, answer: Promise<unknown>): void => {
    answer.then(
      (result) => answers.push({ at: at(), as, result }),
      (error: Error & Record<string, unknown>) => answers.push({
        at: at(), as,
        error: { name: error.name, message: error.message, code: error.code, hostGap: error.hostGap, hostTookRequest: error.hostTookRequest },
      }),
    );
  };
  const listeners = new Map<number, Record<string, (event: unknown) => void>>();

  const run = (step: Step): void => {
    const host = (): Host => hostOf(step.host);
    switch (step.do) {
      case 'start': return linkOf(step.host).start();
      case 'stop': return linkOf(step.host).stop();
      case 'redial': return linkOf(step.host).redialNow();
      case 'shutdown': return linkOf(step.host).shutdown();
      case 'shutdownHub': return hub!.shutdown();
      case 'addHost': return void hub!.addHost(host().name, host().options(), step.sessions);
      case 'removeHost': return hub!.removeHost(host().name);
      case 'hold': return linkOf(step.host).adoptSessions(step.sessions);
      case 'rejoin': return watch(step.as, linkOf(step.host).rejoinSessions(step.sessions));
      case 'adopt': return watch(step.as, hub!.adopt(host().name, step.sessions));
      case 'post': return transport.post(step.command as never);
      case 'request': return watch(step.as, transport.request(step.method as never, step.params as never, step.timeoutMs === undefined ? undefined : { timeoutMs: step.timeoutMs } as never));
      case 'helper': return watch(step.as, step.raw === undefined
        ? linkOf(step.host).requestHelper(step.method as never, step.params as never, step.timeoutMs)
        : linkOf(step.host).requestHelperRaw(step.method as never, step.params as never, Buffer.from(step.raw), step.timeoutMs));
      case 'large': return watch(step.as, linkOf(step.host).requestHelperRaw('writeFileRaw', { path: 'x'.repeat(step.paramBytes) }, Buffer.alloc(step.rawBytes)));
      case 'port': {
        const mine: Record<string, (event: unknown) => void> = {};
        const before = listeners.get(step.renderer);
        listeners.set(step.renderer, mine);
        if (before) throw new Error('one port a renderer');
        // Several links listen to one port.
        return transport.attachRendererPort(step.renderer, {
          postMessage: (message: unknown) => ports.push({ at: at(), renderer: step.renderer, message }),
          on: (name: string, listener: (event: unknown) => void) => {
            const earlier = mine[name];
            mine[name] = (event) => { earlier?.(event); listener(event); };
          },
          start: () => undefined,
          close: () => undefined,
        } as never);
      }
      case 'closePort': return listeners.get(step.renderer)?.close?.(undefined);
      case 'portMessage': return listeners.get(step.renderer)?.message?.({ data: step.message });
      case 'say': return host().endpoint.send(step.message, 'hex' in step ? Buffer.from(step.hex, 'hex') : step.text === undefined ? undefined : Buffer.from(step.text));
      case 'snapshot': host().answer = step.answer; return;
      case 'restart': return host().restart(step.startedAt);
      case 'drop': host().wire?.destroy(); return;
      case 'reach': host().reachable = step.reachable; return;
      case 'holdDials':
        host().dialsHeld = step.held;
        if (!step.held) for (const letThrough of host().waiting.splice(0)) letThrough();
        return;
      case 'owns': answers.push({ at: at(), owns: step.command ? hub!.ownsCommand(step.command as never) : hub!.ownsRequest(step.method as never, step.params as never) }); return;
      case 'look': answers.push({ at: at(), host: hub!.hostOfSession(step.session), livePty: hub!.hasLivePty(step.session) }); return;
      case 'advance': return;
    }
  };

  // A step on the very millisecond a timer fires has no order the port could be held to.
  let firedAt = 0;
  for (const name of ['setTimeout', 'setInterval'] as const) {
    const start = globalThis[name] as unknown as (work: () => void, ms: number) => unknown;
    globalThis[name] = ((work: () => void, ms: number) => start(() => { firedAt = Date.now(); work(); }, ms)) as never;
  }
  try {
    for (const step of steps) {
      if (step.do !== 'advance') {
        if (firedAt === Date.now()) throw new Error(`a timer fired as this step began: ${JSON.stringify(step)}`);
        run(step);
      }
      for (let passed = 0; passed < (step.do === 'advance' ? step.ms : 1); passed += 1) {
        await settle();
        mock.timers.tick(1);
      }
      await settle();
    }
    const states = [...hosts.keys()].map((name) => (only ?? hub?.linkOf(name))?.state ?? null);
    // Copies, because letting go below tells more.
    return { told: [...told], answers: [...answers], ports: [...ports], heard: [...heard], states };
  } finally {
    only?.stop();
    hub?.shutdown();
    for (const host of hosts.values()) host.endpoint.detach('over');
    mock.timers.reset();
  }
}

type Script = [LinkSetting, Step[]];

const advance = (ms: number): Step => ({ do: 'advance', ms });
const say = (message: unknown, text?: string): Step => ({ do: 'say', message, ...(text === undefined ? {} : { text }) } as Step);
const reply = (id: number, result?: unknown): Step => say({ t: 'reply', id, ok: true, result });
const refuse = (id: number, error: Record<string, unknown>): Step => say({ t: 'reply', id, ok: false, error });
const tell = (event: Record<string, unknown>): Step => say({ t: 'event', event });
const exit = (sessionId: string, ptyId: number, exitCode = 0): Step => tell({ type: 'exit', ptyId, sessionId, exitCode, signal: null });
const record = (sessionId: string, wirePtyId: number | null, over: Record<string, unknown> = {}): Record<string, unknown> => ({
  sessionId, taskId: 'task-1', projectId: 'project-1', pid: 4242, alive: true, exitCode: null, wirePtyId, inAltScreen: false, ...over,
});
const holds = (...sessions: unknown[]): Step => ({ do: 'snapshot', answer: { ...EMPTY, sessions } });
const spawn = (as: string, sessionId: string, ptyId: number, hostId?: string): Step => ({
  do: 'request', as, method: 'spawn', params: { sessionId, ptyId, taskId: 'task-1', file: 'mock-agent', ...(hostId === undefined ? {} : { hostId }) },
});
const focus = (rendererId: number, ...sessionIds: string[]): Step => ({ do: 'post', command: { type: 'setRendererFocus', rendererId, sessionIds } });
const port = (renderer: number): Step => ({ do: 'port', renderer });
const ask = (as: string, method: string, params: Record<string, unknown> = {}, timeoutMs?: number): Step => ({ do: 'helper', as, method, params, ...(timeoutMs === undefined ? {} : { timeoutMs }) });
const start: Step = { do: 'start' };
const drop: Step = { do: 'drop' };
const loses: LinkSetting = { hostKeepsBytes: 1 };
/** Output of another terminal, which pushes what came before it out of what the host keeps. */
const noise = [1, 2, 3].map((index) => tell({ type: 'noise', index }));
const parts = splitMessage(7, { t: 'reply', id: 2, ok: true, rawResult: true }, Buffer.from('a long caf\u00e9 of text'), 30);
const part = (index: number, over: Record<string, unknown> = {}): Step => {
  const { json, raw } = parts[index];
  return { do: 'say', message: { ...(json as object), ...over }, hex: Buffer.from(raw).toString('hex') };
};

export const LINK_SCRIPTS: Script[] = [
  // Dial, hand over, stop, and dial again. The commands posted before the first connection are kept.
  [{}, [focus(1, 's1', 's2'), focus(2, 's2', 's3'), { do: 'post', command: { type: 'setTapped', sessionIds: ['s1'] } }, { do: 'post', command: { type: 'write', ptyId: 4, data: 'x' } }, start, start, advance(50), { do: 'post', command: { type: 'forgetRenderer', rendererId: 1 } }, { do: 'stop' }, advance(50), start, advance(50), { do: 'shutdown' }, advance(700)]],
  // Out of reach: the waits double to their limit, and a redial goes at once.
  [{}, [{ do: 'reach', reachable: false }, start, advance(1750), { do: 'redial' }, advance(50), { do: 'reach', reachable: true }, advance(700), drop, advance(20), { do: 'reach', reachable: false }, advance(700)]],
  [{ initialDelayMs: 60_000, maxDelayMs: 600_000 }, [start, advance(20), { do: 'redial' }, advance(20), drop, advance(20), { do: 'redial' }, advance(20)]],
  [{}, [{ do: 'redial' }, advance(20), { do: 'stop' }, { do: 'redial' }, advance(20)]],
  // A dial that answers after the stop, one that fails after it, and one another loop took over from.
  [{}, [{ do: 'holdDials', held: true }, start, { do: 'stop' }, { do: 'holdDials', held: false }, advance(700)]],
  [{}, [{ do: 'holdDials', held: true }, start, { do: 'stop' }, { do: 'reach', reachable: false }, { do: 'holdDials', held: false }, advance(700)]],
  [{}, [{ do: 'holdDials', held: true }, start, { do: 'stop' }, start, { do: 'redial' }, { do: 'holdDials', held: false }, advance(700)]],
  // Answers of every kind, one twice, and one for nobody.
  [{}, [start, ask('plain', 'hostInfo'), ask('nothing', 'unwatchFiles', { sessionId: 's1' }), ask('text', 'readFile', { path: '/a' }), ask('failed', 'jsonPatch'), ask('overflow', 'readFile', { path: '/b' }), ask('named', 'readFile', { path: '/c' }),
    reply(2, { home: '/home/dev', shellPath: '/bin/sh', shellName: 'sh' }), reply(2, 'again'), reply(3), say({ t: 'reply', id: 4, ok: true, rawResult: true }, 'caf\u00e9'), refuse(5, { message: 'no', name: 'Odd', code: 'EACCES' }),
    refuse(6, { message: 'a 300000 byte JSON body is over the 262144 byte limit', name: 'RangeError' }), refuse(7, { message: 'a 300000 byte JSON body is over the 262144 byte limit', name: 'Error' }), reply(99, 1), say({ t: 'later' }), say('text')]],
  [{}, [start, { do: 'helper', as: 'raw', method: 'writeFileRaw', params: { path: '/a' }, raw: 'bytes' }, { do: 'large', as: 'params', paramBytes: 262_144 - 1024, rawBytes: 0 }, { do: 'large', as: 'raw too large', paramBytes: 1, rawBytes: 1024 * 1024 + 1 }, { do: 'large', as: 'both fit', paramBytes: 200_000, rawBytes: 1024 * 1024 }, reply(2, { written: 5 }), reply(3, { written: 1 }), advance(50)]],
  // Waits that end: never connected, up and silent, down for a part of it, and down for half of it.
  [{ requestTimeoutMs: 1000 }, [ask('never sent', 'hostInfo'), advance(1100), start, advance(20), ask('silent', 'hostInfo'), ask('its own wait', 'hostInfo', {}, 2600), advance(1200), { do: 'request', as: 'spawn', method: 'spawn', params: { sessionId: 's1', ptyId: 1 }, timeoutMs: 1499 }, advance(1600)]],
  [{ requestTimeoutMs: 2000 }, [start, advance(20), ask('brief', 'runCommand'), { do: 'reach', reachable: false }, drop, advance(300), { do: 'reach', reachable: true }, advance(2000), ask('long', 'runCommand'), { do: 'reach', reachable: false }, drop, advance(1100), { do: 'reach', reachable: true }, advance(1200)]],
  [{ requestTimeoutMs: 2000 }, [start, advance(20), { do: 'reach', reachable: false }, drop, advance(100), ask('made while down', 'runCommand'), advance(1100), { do: 'reach', reachable: true }, advance(1200), ask('stopped', 'runCommand'), { do: 'stop' }, advance(10), ask('after the stop', 'runCommand'), advance(2100)]],
  // A drop that loses answers: asked again, failed at once, still running, and not said.
  [loses, [start, advance(20), ask('read', 'hostInfo'), ask('command', 'runCommand', { file: 'make' }), ask('running', 'runCommand', { file: 'long' }), advance(600), drop, advance(1), reply(2, 'lost'), reply(3, 'lost'), ...noise, { do: 'snapshot', answer: { ...EMPTY, running: [4] } }, advance(700), reply(2, 'second'), reply(4, 'made')]],
  [loses, [start, advance(20), ask('command', 'runCommand', { file: 'make' }), ask('checked write', 'writeFiles', { files: [{ path: '/a', content: '', expect: null }] }), ask('plain write', 'writeFiles', { files: [{ path: '/a', content: '' }] }), advance(600), drop, ...noise, advance(700), advance(30_000)]],
  [loses, [start, advance(20), advance(600), drop, ...noise, ask('not taken', 'runCommand'), advance(700), reply(2, 'x')]],
  // The first snapshot after the gap gets no answer. The next connection settles it.
  [{ ...loses, requestTimeoutMs: 3000 }, [start, advance(20), ask('command', 'runCommand', {}, 9000), advance(600), drop, ...noise, { do: 'snapshot', answer: null }, advance(700), drop, { do: 'snapshot', answer: { ...EMPTY, running: [] } }, advance(4000)]],
  // Another program answers, which never had the requests.
  [{}, [start, advance(20), ask('command', 'runCommand'), ask('read', 'hostInfo'), advance(600), { do: 'restart', startedAt: 'second' }, drop, advance(700), reply(3, 'info')]],
  [{}, [{ do: 'restart', startedAt: 5 }, start, advance(20), { do: 'restart', startedAt: 5 }, drop, advance(700), { do: 'restart', startedAt: null }, drop, advance(700)]],
  // Sessions: an exit while down that the stream brings, one it lost, one the host forgot, and one to bind.
  [{}, [start, spawn('one', 's1', 1), spawn('two', 's2', 2), spawn('refused', 's3', 3), reply(2, { ok: true, pid: 4242 }), reply(3, { ok: true, pid: 4243 }), reply(4, { ok: false, error: { message: 'no' } }), exit('s1', 1, 7), exit('s1', 1, 7), exit('s2', 9), exit('s4', 4), holds(record('s2', 2)), drop, advance(700)]],
  [loses, [start, ...[1, 2, 3, 4].map((id) => spawn(`s${id}`, `s${id}`, id)), ...[1, 2, 3, 4].map((id) => reply(id + 1, { ok: true, pid: id })), drop, exit('s1', 1, 3), ...noise,
    holds(record('s1', 1, { alive: false, exitCode: 3 }), record('s2', 2, { alive: false }), record('s4', null), record('s5', 5), record('s6', null, { alive: false })), advance(700), refuse(7, { message: 'gone', name: 'Error' }), exit('s1', 1, 3), advance(20)]],
  [{ requestTimeoutMs: 500 }, [{ do: 'hold', sessions: [{ sessionId: 's1', ptyId: 1 }] }, holds(record('s1', null)), start, advance(20), reply(2, { ok: true }), advance(600), drop, advance(700)]],
  // Snapshots that fail, and one too odd to read is left out: the original has no answer for it.
  [{ requestTimeoutMs: 500 }, [{ do: 'snapshot', answer: null }, start, refuse(1, { message: 'no snapshot', name: 'Error', code: 'E1' }), drop, advance(300), refuse(2, { message: 'again', name: 'Error' }), drop, advance(1000)]],
  // Take back: one alive, one dead, one unknown, one the host refuses, and one it answers with nothing.
  [{ requestTimeoutMs: 800 }, [start, advance(20), holds(record('s1', null), record('s2', null, { alive: false }), record('s3', null), record('s4', null), record('s5-with-a-long-id', null)),
    { do: 'rejoin', as: 'rejoin', sessions: [{ sessionId: 's1', ptyId: 1 }, { sessionId: 's2', ptyId: 2 }, { sessionId: 'none', ptyId: 9 }, { sessionId: 's3', ptyId: 3 }, { sessionId: 's4', ptyId: 4 }, { sessionId: 's5-with-a-long-id', ptyId: 5 }] },
    reply(3, { ok: true }), reply(4, { ok: false }), refuse(5, { message: 'odd', name: 'Error' }), advance(900), exit('s1', 1, 0), exit('s1', 1, 0), exit('s3', 3, 0), exit('s3', 3, 0)]],
  [{ requestTimeoutMs: 800 }, [{ do: 'rejoin', as: 'no answer', sessions: [{ sessionId: 's1', ptyId: 1 }] }, advance(900)]],
  // Windows: output to those that show the session, the scrollback of two that count alike, and one that never came.
  [{}, [port(1), port(2), start, focus(1, 's1', 's2'), focus(2, 's2'), say({ t: 'port', message: { type: 'data', sessionId: 's1', seq: 1 } }, 'one'), say({ t: 'port', message: { type: 'data', sessionId: 's2', seq: 2 } }, 'caf\u00e9'), say({ t: 'port', message: { type: 'data', sessionId: 's3', seq: 3 } }, 'none'),
    { do: 'portMessage', renderer: 1, message: { type: 'write', data: 'typed \u00e9', sessionId: 's1' } }, { do: 'portMessage', renderer: 2, message: { type: 'ack', sessionId: 's1', bytes: 5 } },
    ...[1, 2, 3].map((renderer): Step => ({ do: 'request', as: `scrollback ${renderer}`, method: 'getScrollbackForRenderer', params: { sessionId: 's1', rendererId: renderer, requestId: 5, full: true } })),
    say({ t: 'port', message: { type: 'scrollback', requestId: 2, sessionId: 's1' } }, 'replay'), say({ t: 'port', message: { type: 'scrollback', requestId: 2, sessionId: 's1' } }, 'twice'), reply(3, { sentToPort: true }), reply(2, { sentToPort: true }), reply(4, { sentToPort: false, text: 'here' }),
    say({ t: 'port', message: { type: 'scrollback', requestId: 1, sessionId: 's1' } }, 'late'), { do: 'closePort', renderer: 2 }, say({ t: 'port', message: { type: 'data', sessionId: 's2', seq: 4 } }, 'to one'), focus(3, 's9'), { do: 'stop' }, { do: 'portMessage', renderer: 1, message: { type: 'write', data: 'late', sessionId: 's1' } }]],
  [{ requestTimeoutMs: 400 }, [port(1), start, { do: 'request', as: 'timed out', method: 'getScrollbackForRenderer', params: { sessionId: 's1', rendererId: 1, requestId: 1 } }, advance(500), say({ t: 'port', message: { type: 'scrollback', requestId: 1 } }, 'late')]],
  // Answers that hold no result where the link reads one.
  [{}, [port(1), start, advance(20), spawn('nothing', 's1', 1), reply(2), spawn('null', 's2', 2), reply(3, null), { do: 'request', as: 'scrollback', method: 'getScrollbackForRenderer', params: { sessionId: 's1', rendererId: 1, requestId: 5 } }, reply(4), say({ t: 'port', message: { type: 'scrollback', requestId: 1, sessionId: 's1' } }, 'after all'),
    holds(record('s3', null), record('s4', null)), { do: 'rejoin', as: 'rejoin', sessions: [{ sessionId: 's3', ptyId: 3 }, { sessionId: 's4', ptyId: 4 }] }, reply(6), reply(7, null), advance(20), exit('s1', 1), exit('s1', 1)]],
  // A message in parts: whole, out of order, cut by a drop that lost nothing, and by a gap.
  [{}, [start, ask('text', 'readFile', { path: '/a' }), ...parts.map((_, index) => part(index)), part(1), part(0), part(0, { index: 5 }), part(0, { index: 0, last: true })]],
  [{}, [start, ask('text', 'readFile', { path: '/a' }), part(0), drop, advance(300), ...parts.slice(1).map((_, index) => part(index + 1))]],
  [loses, [start, ask('text', 'readFile', { path: '/a' }), part(0), drop, ...noise, advance(300), ...parts.slice(1).map((_, index) => part(index + 1)), advance(20)]],
];

const HUB: LinkSetting = { hub: true };
const add = (host: string, sessions?: Session[]): Step => ({ do: 'addHost', host, ...(sessions ? { sessions } : {}) });
const on = (host: string, step: Step): Step => ({ ...step, host });
const write = (ptyId: number): Record<string, unknown> => ({ type: 'write', ptyId, data: 'x' });
const look = (session: string): Step => ({ do: 'look', session });
const post = (command: Record<string, unknown>): Step => ({ do: 'post', command });

export const HUB_SCRIPTS: Script[] = [
  // Spawns that come to nothing: refused, unanswered, on no host, and naming none.
  [{ ...HUB, requestTimeoutMs: 500 }, [spawn('unknown', 's9', 9, 'z'), spawn('none', 's8', 8), spawn('empty', 's7', 7, ''), add('a'), advance(20), spawn('refused', 's1', 1, 'a'), on('a', reply(2, { ok: false, error: { message: 'busy' } })), look('s1'), spawn('silent', 's2', 2, 'a'), look('s2'), advance(600), look('s2')]],
  [HUB, [add('a'), advance(20), spawn('no result', 's1', 1, 'a'), look('s1'), on('a', reply(2)), look('s1')]],
  // What every host is told, with two of them.
  [HUB, [add('a'), add('b'), advance(20), port(1), focus(1, 's1', 's2'), post({ type: 'setTapped', sessionIds: ['s2'] }), on('a', say({ t: 'port', message: { type: 'data', sessionId: 's1' } }, 'from a')), on('b', say({ t: 'port', message: { type: 'data', sessionId: 's2' } }, 'from b')), spawn('one', 's1', 1, 'a'), on('a', reply(2, { ok: true })), spawn('two', 's2', 2, 'b'), on('b', reply(2, { ok: true })), { do: 'removeHost', host: 'a' }, look('s1'), look('s2'), post(write(2))]],
  // Exits: of the PTY, and the late one of a PTY that was replaced.
  [HUB, [add('a'), spawn('one', 's1', 1, 'a'), on('a', reply(2, { ok: true })), spawn('again', 's1', 2, 'a'), on('a', reply(3, { ok: true })), on('a', exit('s1', 1)), look('s1'), on('a', exit('s1', 2)), look('s1'), { do: 'request', as: 'after', method: 'getScrollback', params: { sessionId: 's1' } }, on('a', reply(4, 'kept'))]],
  // A drop, sessions lost and adoptable, and a host added twice.
  [HUB, [add('a'), add('b'), spawn('one', 's1', 1, 'a'), on('a', reply(2, { ok: true })), on('a', holds(record('s7', 7))), on('a', drop), advance(300), look('s1'), post(write(1)), add('a'), advance(20), look('s1')]],
  // Windows and focus: before a host is added, after, and once forgotten.
  [HUB, [port(1), port(2), focus(1, 's1'), focus(2, 's2'), post({ type: 'setTapped', sessionIds: ['s1'] }), add('a'), advance(20), post({ type: 'forgetRenderer', rendererId: 1 }), add('b'), advance(20),
    on('b', say({ t: 'port', message: { type: 'data', sessionId: 's2' } }, 'out')), { do: 'portMessage', renderer: 1, message: { type: 'write', sessionId: 's1', data: 'x' } }, { do: 'portMessage', renderer: 2, message: { type: 'write', sessionId: 's2', data: 'y' } }]],
  // Held at the start, taken back, and let go.
  [HUB, [on('a', holds(record('s1', null), record('s2', null))), add('a', [{ sessionId: 's1', ptyId: 1 }]), advance(20), on('a', reply(2, { ok: true })), post(write(1)),
    { do: 'adopt', host: 'a', as: 'adopt', sessions: [{ sessionId: 's2', ptyId: 2 }, { sessionId: 's3', ptyId: 3 }] }, look('s2'), on('a', reply(4, { ok: true })), look('s2'), look('s3'), { do: 'adopt', host: 'z', as: 'no host', sessions: [{ sessionId: 's5', ptyId: 5 }] }, look('s5'),
    { do: 'removeHost', host: 'a' }, look('s1'), post(write(1)), { do: 'removeHost', host: 'a' }, advance(300)]],
  [{ ...HUB, requestTimeoutMs: 300 }, [add('a'), advance(20), on('a', { do: 'snapshot', answer: null }), { do: 'adopt', host: 'a', as: 'silent', sessions: [{ sessionId: 's1', ptyId: 1 }] }, advance(400), look('s1')]],
  // The app quits with a start under way.
  [HUB, [add('a'), add('b'), advance(20), spawn('one', 's1', 1, 'a'), { do: 'shutdownHub' }, advance(50)]],
  // The links count their handled errors apart.
  [HUB, [add('a'), add('b'), ...['a', 'a', 'b'].map((host) => on(host, part(1)))]],
];

const kill = (ptyId: number) => post({ type: 'kill', ptyId });
const remove = (sessionId: string) => post({ type: 'removeSession', sessionId });

/** What the desktop app does since a removed session no longer takes its terminal's way to the host with it. */
export const HUB_SCRIPTS_NEWER: Script[] = [
  // Two hosts: each spawn, command and request goes to its own.
  [HUB, [add('a'), add('b'), advance(20), spawn('one', 's1', 1, 'a'), spawn('two', 's2', 2, 'b'), on('a', reply(2, { ok: true, pid: 1 })), on('b', reply(2, { ok: true, pid: 2 })), look('s1'), look('s2'), look('s3'),
    post(write(1)), post(write(2)), post(write(3)), post({ type: 'setActivity', sessionId: 's2', activity: 'idle' }), post({ type: 'cliStop', id: 'x' }), post({ type: 'shutdown' }),
    { do: 'request', as: 'scrollback', method: 'getScrollback', params: { sessionId: 's2' } }, on('b', reply(3, 'text')), { do: 'request', as: 'drain', method: 'drainWrites', params: { ptyId: 1 } }, on('a', reply(3)),
    ...[['getDiagnostics', {}], ['getScrollback', { sessionId: 's9' }], ['drainWrites', { ptyId: 9 }], ['ping', {}], ['remote', {}]].map(([method, params], index): Step => ({ do: 'request', as: `core ${index}`, method: method as string, params: params as Record<string, unknown> })),
    { do: 'owns', command: write(1) }, { do: 'owns', command: write(9) }, { do: 'owns', command: { type: 'removeSession', sessionId: 's1' } }, { do: 'owns', command: { type: 'setTapped', sessionIds: [] } }, { do: 'owns', command: { type: 'shutdown' } },
    { do: 'owns', method: 'spawn', params: { hostId: 'z' } }, { do: 'owns', method: 'spawn', params: {} }, { do: 'owns', method: 'getScrollback', params: { sessionId: 's1' } }, { do: 'owns', method: 'drainWrites', params: { ptyId: 9 } }, { do: 'owns', method: 'ping', params: {} },
    post({ type: 'removeSession', sessionId: 's1' }), look('s1'), post(write(1)), post({ type: 'removeSession', sessionId: 's1' })]],
  // A session that is removed before its kill: the kill still goes to the host, until the terminal has exited.
  [HUB, [add('a'), advance(20), spawn('one', 's1', 1, 'a'), on('a', reply(2, { ok: true })), remove('s1'), look('s1'), { do: 'owns', command: { type: 'kill', ptyId: 1 } }, kill(1), on('a', exit('s1', 1)), { do: 'owns', command: { type: 'kill', ptyId: 1 } }, kill(1)]],
  // Removed while the host has not answered its start: the session keeps its way too, and a second removal after the answer ends it.
  [HUB, [add('a'), advance(20), spawn('one', 's1', 1, 'a'), remove('s1'), look('s1'), on('a', reply(2, { ok: true })), look('s1'), remove('s1'), look('s1'), kill(1), on('a', exit('s1', 1)), look('s1')]],
  // The same with a start the host refuses, one it never answers, and one its session's next start comes before.
  [HUB, [add('a'), advance(20), spawn('one', 's1', 1, 'a'), remove('s1'), on('a', reply(2, { ok: false, error: { message: 'busy' } })), look('s1'), kill(1)]],
  [{ ...HUB, requestTimeoutMs: 500 }, [add('a'), advance(20), spawn('silent', 's1', 1, 'a'), remove('s1'), look('s1'), advance(600), look('s1'), kill(1)]],
  [HUB, [add('a'), advance(20), spawn('one', 's1', 1, 'a'), on('a', reply(2, { ok: true })), spawn('again', 's1', 2, 'a'), remove('s1'), look('s1'), on('a', reply(3, { ok: true })), remove('s1'), look('s1'), kill(1), kill(2)]],
  // A removed session that the host then says it lost.
  [HUB, [add('a'), advance(20), spawn('one', 's1', 1, 'a'), on('a', reply(2, { ok: true })), remove('s1'), on('a', drop), advance(300), look('s1'), kill(1)]],
];
