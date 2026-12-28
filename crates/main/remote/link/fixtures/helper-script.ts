// Runs the original helper against scripted apps on an in-memory stream, a scripted pty core and one disk and clock.
// An app is the original's endpoint and a script. The core's part is played: what it is asked is told, and what
// it answers is written out here. `tests/helper_script.rs` runs the port through the same steps.
import { mock } from 'node:test';
import { crc32 } from 'node:zlib';
import { duplexPair, type Duplex } from 'node:stream';
import { HelperServer } from '../../../../../src/main/remote/helper/helper-server';
import { HOST_LOGIN_SHELL } from '../../../../../src/main/remote/protocol/messages';
import { ResumeEndpoint } from '../../../../../src/main/remote/protocol/resume-endpoint';
import { Disk, type DiskStep } from './disk-script';

const START_MS = 1_000_000;
const HOME = '/home/dev';

export interface HelperSetting {
  env?: Record<string, string>;
  home?: string;
  programDirectory?: string;
  maxSplitMessageBytes?: number;
  /** How much the helper keeps for a resume. One byte keeps one frame. */
  keepsBytes?: number;
}

type Step =
  | DiskStep
  /** An app starts, with nothing of what another start of it knew. */
  | { do: 'app'; app: string; identity: Record<string, unknown>; role?: 'helper' }
  | { do: 'connect' | 'drop'; app: string }
  /** The app sends this. */
  | { do: 'say'; app: string; message: unknown; text?: string }
  /** The core answers the oldest request of this method that waits. */
  | { do: 'answer'; method: string; result?: unknown; error?: { message: string; code?: string } }
  /** The same, with this many letters: as a text, or in an object. */
  | { do: 'answerLong'; method: string; letters: number; inObject?: boolean }
  /** The core sends a replay to the port, and then answers the request for it. */
  | { do: 'replay'; requestId: number; letters: number }
  | { do: 'post'; message: Record<string, unknown> }
  | { do: 'event'; event: Record<string, unknown> }
  | { do: 'altScreen'; sessions: string[] }
  | { do: 'look' | 'dispose' }
  | { do: 'advance'; ms: number };

/** The text itself when it is short, else its length and checksum. */
const shown = (text: string): string => (text.length > 200 ? `${text.length} #${crc32(text).toString(16)}` : text);
const letters = (count: number): string => 'x'.repeat(count);

export async function runHelperScript(setting: HelperSetting, steps: Step[]): Promise<unknown> {
  const did: unknown[] = [];
  const heard: unknown[] = [];
  const at = (): number => Date.now() - START_MS;
  const note = (fact: Record<string, unknown>): void => { did.push({ at: at(), ...fact }); };

  mock.timers.enable({ apis: ['setTimeout', 'setInterval', 'Date'], now: START_MS });
  // A step on the very millisecond a timer fires has no order the port could be held to.
  let firedAt = 0;
  for (const name of ['setTimeout', 'setInterval'] as const) {
    const start = globalThis[name] as unknown as (work: () => void, ms: number) => unknown;
    globalThis[name] = ((work: () => void, ms: number) => start(() => { firedAt = Date.now(); work(); }, ms)) as never;
  }
  // Real, because only the timers are mocked: every promise that can settle has settled after it.
  const settle = async (): Promise<void> => {
    for (let round = 0; round < 6; round += 1) await new Promise((resolve) => { setImmediate(resolve); });
  };
  const disk = new Disk();
  const putBack = disk.install();

  const helper = new HelperServer({
    homeDirectory: setting.home ?? HOME,
    baseEnv: setting.env ?? { HOME, SHELL: '/bin/zsh', PATH: '/usr/bin' },
    procDirectory: '/proc',
    programDirectory: setting.programDirectory,
    processId: 4242,
    maxSplitMessageBytes: setting.maxSplitMessageBytes,
    endpoint: setting.keepsBytes ? { retainLimitBytes: setting.keepsBytes } : {},
    coreDeps: { platform: 'linux', coalesceMs: 0, resolveAgent: () => undefined, transcriptSinkFor: () => null },
    log: (line) => note({ log: line }),
    retire: () => note({ retired: true }),
  });

  // The core's part.
  interface Waiting { method: string; resolve: (result: unknown) => void; reject: (error: Error) => void }
  interface Port { close(): void; postMessage(message: unknown): void; on(name: string, listener: (event: { data: unknown }) => void): void }
  const waiting: Waiting[] = [];
  let port: Port | null = null;
  let altScreen: string[] = [];
  Object.assign(helper.core, {
    handleCommand: (command: { type: string }) => {
      note({ command });
      // As the core does.
      if (command.type === 'forgetRenderer') port?.close();
    },
    handleRequest: (method: string, params: unknown) => {
      note({ asked: method, params });
      return new Promise((resolve, reject) => { waiting.push({ method, resolve, reject }); });
    },
    attachRendererPort: (rendererId: number, attached: Port) => {
      note({ attached: rendererId });
      port = attached;
      attached.on('message', ({ data }) => note({ port: data }));
    },
    getDiagnostics: () => ({ dimensions: altScreen.map((sessionId) => ({ sessionId, inAltScreen: true })) }),
  });
  const oldest = (method: string): Waiting => {
    const index = waiting.findIndex((asked) => asked.method === method);
    if (index === -1) throw new Error(`the core was not asked: ${method}`);
    return waiting.splice(index, 1)[0];
  };

  const apps = new Map<string, { endpoint: ResumeEndpoint; wire: Duplex | null }>();
  const appOf = (name: string): { endpoint: ResumeEndpoint; wire: Duplex | null } => {
    const app = apps.get(name);
    if (!app) throw new Error(`no app ${name}`);
    return app;
  };
  const addApp = (name: string, identity: Record<string, unknown>, role: 'link' | 'helper'): void => {
    const hear = (fact: Record<string, unknown>): void => { heard.push({ at: at(), app: name, ...fact }); };
    const endpoint = new ResumeEndpoint({
      onMessage: (json, raw) => {
        const message = json as { error?: { stack?: string } };
        // The port's errors have no stack.
        if (message.error) delete message.error.stack;
        const text = JSON.stringify(json);
        hear({ json: text.length > 1000 ? shown(text) : json, ...(raw.length > 0 ? { raw: shown(raw.toString('latin1')) } : {}) });
      },
      onAttached: () => hear({ attached: true }),
      onDetached: (reason) => hear({ detached: reason }),
      onGap: (gap) => hear({ gap: { direction: gap.direction, lostFrom: gap.lostFrom, lostTo: gap.lostTo, cause: gap.cause } }),
      onError: (error) => { throw error; },
    }, { role, protocol: { min: 1, max: 1 }, identity });
    apps.set(name, { endpoint, wire: null });
  };

  const run = (step: Step): void => {
    switch (step.do) {
      case 'app': return addApp(step.app, step.identity, step.role ?? 'link');
      case 'connect': {
        const [appSide, helperSide] = duplexPair();
        appSide.on('close', () => helperSide.destroy());
        helperSide.on('close', () => appSide.destroy());
        helper.accept(helperSide);
        appOf(step.app).endpoint.attach(appSide);
        appOf(step.app).wire = appSide;
        return;
      }
      case 'drop': appOf(step.app).wire?.destroy(); return;
      case 'say': return appOf(step.app).endpoint.send(step.message, step.text === undefined ? undefined : Buffer.from(step.text));
      case 'answer': {
        const asked = oldest(step.method);
        return step.error ? asked.reject(Object.assign(new Error(step.error.message), step.error.code ? { code: step.error.code } : {})) : asked.resolve(step.result);
      }
      case 'answerLong': return oldest(step.method).resolve(step.inObject ? { text: letters(step.letters) } : letters(step.letters));
      case 'replay': {
        const asked = oldest('getScrollbackForRenderer');
        try {
          port!.postMessage({ type: 'scrollback', requestId: step.requestId, data: letters(step.letters) });
          return asked.resolve({ sentToPort: true });
        } catch (error) {
          return asked.reject(error as Error);
        }
      }
      case 'post': return port!.postMessage(step.message);
      case 'event': return (helper as unknown as { onCoreEvent(event: unknown): void }).onCoreEvent(step.event);
      case 'altScreen': altScreen = step.sessions; return;
      case 'look': return note({ connected: helper.connected, live: helper.liveSessionCount, snapshot: helper.snapshot() });
      case 'dispose': return helper.dispose();
      case 'advance': return;
      default: return disk.apply(step);
    }
  };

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
    // Copies, because letting go below tells more.
    return { did: [...did], heard: [...heard], log: [...disk.log], left: disk.left() };
  } finally {
    helper.dispose();
    for (const app of apps.values()) app.endpoint.detach('over');
    putBack();
    mock.timers.reset();
  }
}

type Script = [HelperSetting, Step[]];

const advance = (ms: number): Step => ({ do: 'advance', ms });
const write = (path: string, text: string, mode?: number): Step => ({ do: 'write', path: `${HOME}/${path}`, text, ...(mode === undefined ? {} : { mode }) });
const app = (name: string, over: Record<string, unknown> = {}): Step => ({ do: 'app', app: name, identity: { installId: 'install-a', bootId: 'boot-1', label: 'a test computer', joinsParts: 1, ...over } });
const connect = (name = 'a'): Step => ({ do: 'connect', app: name });
const drop = (name = 'a'): Step => ({ do: 'drop', app: name });
const start = [app('a'), connect()];
const on = (name: string, step: Step): Step => ({ ...step, app: name } as Step);
const ask = (id: number, method: string, params: unknown = {}, text?: string): Step => ({ do: 'say', app: 'a', message: { t: 'request', id, method, params }, ...(text === undefined ? {} : { text }) });
const command = (body: Record<string, unknown>): Step => ({ do: 'say', app: 'a', message: { t: 'command', command: body } });
const spawn = (id: number, sessionId: string, ptyId: number, over: Record<string, unknown> = {}): Step => ask(id, 'spawn', {
  ptyId, sessionId, projectId: 'project-1', taskId: 'task-1', file: 'mock-agent', args: ['--flag'], cwd: HOME, env: { TERM: 'xterm-256color' }, cols: 80, rows: 24, ...over,
});
const started = (pid: number): Step => ({ do: 'answer', method: 'spawn', result: { ok: true, pid, previousScrollback: '' } });
const event = (body: Record<string, unknown>): Step => ({ do: 'event', event: body });
const exit = (sessionId: string, ptyId: number, exitCode = 0): Step => event({ type: 'exit', ptyId, sessionId, exitCode, signal: null });
/** Output of a session, which pushes what came before it out of what the helper keeps. */
const noise = [1, 2, 3].map((index) => event({ type: 'noise', index }));
const look: Step = { do: 'look' };
const at = (path: string): string => `${HOME}/${path}`;
const suspend = (id: number, ownerEpoch: number, ...sessions: unknown[]): Step => ask(id, 'suspendAll', { ownerEpoch, sessions });
const VERSIONS = '.kangentic/host';
const versions = ['0.51.0', '0.52.0', '0.53.0'].map((version) => write(`${VERSIONS}/${version}/.complete`, ''));

export const HELPER_SCRIPTS: Script[] = [
  // A terminal from its start to its end, over a drop. The app hears of the end once, and lets go of it.
  [{}, [...start, spawn(1, 's1', 41), started(900), look, command({ type: 'write', ptyId: 41, data: 'ls\r' }), event({ type: 'userInput', ptyId: 1, sessionId: 's1' }), event({ type: 'altScreen', sessionId: 's1', inAltScreen: true }), { do: 'altScreen', sessions: ['s1', 's9'] },
    ask(2, 'snapshot'), ask(3, 'drainWrites', { ptyId: 41 }), { do: 'answer', method: 'drainWrites' }, ask(4, 'drainWrites', { ptyId: 7 }), drop(), advance(5), exit('s1', 1, 3), look, connect(), command({ type: 'write', ptyId: 41, data: 'late' }), command({ type: 'removeSession', sessionId: 's1' }), look, exit('s1', 1, 3), event({ type: 'exit', ptyId: 9, sessionId: 's9', exitCode: 0, signal: null })]],
  // The app lets go of a session that still runs, and of one it never had.
  [{}, [...start, spawn(1, 's1', 41), started(900), command({ type: 'removeSession', sessionId: 's1' }), command({ type: 'removeSession', sessionId: 's2' }), look, exit('s1', 7), look, exit('s1', 1), look, command({ type: 'kill', ptyId: 99 }), command({ type: 'setTapped', sessionIds: ['s1'] })]],
  // A second agent for a task: beside one that runs, beside one that starts, and for the same session again.
  [{}, [...start, spawn(1, 's1', 41), spawn(2, 's2', 42), spawn(3, 's1', 43), started(900), started(901), spawn(4, 's2', 44), spawn(5, 's3', 45, { taskId: null }), started(902), spawn(6, 's4', 46, { taskId: '' }), started(903), spawn(7, 's5', 47, { taskId: null }), started(904), look, exit('s1', 2), spawn(8, 's2', 48), started(905), look]],
  // Starts that fail, and ones ended before they started.
  [{}, [...start, spawn(1, 's1', 41), { do: 'answer', method: 'spawn', result: { ok: false, error: { message: 'no such program', code: 'ENOENT' }, previousScrollback: '' } }, spawn(2, 's1', 42), { do: 'answer', method: 'spawn', error: { message: 'the core failed', code: 'EIO' } }, look,
    spawn(3, 's1', 43), command({ type: 'write', ptyId: 43, data: 'x' }), command({ type: 'kill', ptyId: 43 }), spawn(4, 's2', 44), started(900), look, started(901), look]],
  // Two starts under way with one id of the app. Only the newer is found by it, and neither once one is answered.
  [{}, [...start, spawn(1, 's1', 41), spawn(2, 's2', 41, { taskId: 'task-2' }), command({ type: 'kill', ptyId: 41 }), ask(3, 'programInfo'), started(900), look, started(901), look, command({ type: 'write', ptyId: 41, data: 'x' }), exit('s1', 1), exit('s2', 2), look]],
  // The login shell, the host's environment, and a program the spawn names itself.
  ...([['/usr/bin/bash'], ['/usr/bin/fish'], ['/usr/bin/nu'], ['/bin/dash'], ['/usr/bin/ZSH'], ['/bin/ksh'], ['']] as const).map(([shell]): Script => [
    { env: { HOME, PATH: '/usr/bin', TERM: 'dumb', SSH_CONNECTION: '10.0.0.2 5000 10.0.0.9 22', SSH_AUTH_SOCK: '/tmp/agent', NODE_OPTIONS: '--inspect', NODE_PATH: '/x', _: '/usr/bin/node', SHELL: shell } },
    [...start, ask(1, 'hostInfo'), spawn(2, 's1', 41, { file: HOST_LOGIN_SHELL, args: ['-i'] })],
  ]),
  [{ env: {}, home: '/home/dev/../dev/' }, [...start, ask(1, 'hostInfo'), spawn(2, 's1', 41)]],
  // Who may talk to the helper: another installation only while nobody is there and nothing runs.
  [{}, [app('b', { installId: 'install-b', bootId: 'boot-b', label: 'another one' }), app('none', { installId: '' }), app('missing', { installId: null }), app('number', { installId: 7, bootId: 1.5, label: true, joinsParts: '1' }), { do: 'app', app: 'odd', role: 'helper', identity: {} }, ...start,
    connect('b'), connect('none'), connect('missing'), connect('odd'), spawn(1, 's1', 41), started(900), drop(), connect('b'), look, exit('s1', 1), connect('b'), look, connect(), drop('b'), advance(3), connect('number'), look, connect('b'), connect()]],
  // The app starts again: it hears the answers to its own requests only, and binds the sessions by new ids.
  [{}, [...start, spawn(1, 's1', 41), started(900), spawn(2, 's2', 42, { taskId: 'task-2' }), started(901), ask(3, 'getScrollback', { sessionId: 's1' }), drop(), app('again', { bootId: 'boot-2' }), connect('again'), look, on('again', ask(1, 'getScrollback', { sessionId: 's2' })), { do: 'answer', method: 'getScrollback', result: 'for the first' }, on('again', ask(2, 'snapshot')),
    { do: 'answer', method: 'getScrollback', result: 'for the second' }, on('again', ask(3, 'rebind', { sessionId: 's1', ptyId: 1 })), on('again', ask(4, 'rebind', { sessionId: 's1', ptyId: 2 })), on('again', ask(5, 'rebind', { sessionId: 's2', ptyId: 1 })), on('again', ask(6, 'rebind', { sessionId: 's9', ptyId: 3 })),
    on('again', command({ type: 'write', ptyId: 1, data: 'to two' })), on('again', command({ type: 'write', ptyId: 2, data: 'to one' })), on('again', command({ type: 'write', ptyId: 41, data: 'to nobody' })), exit('s1', 1, 5), exit('s2', 2, 6), look]],
  // The app starts again with a start under way, which is bound to the id the first one gave.
  [{}, [...start, spawn(1, 's1', 41), drop(), app('again', { bootId: 'boot-2' }), connect('again'), started(900), look, on('again', command({ type: 'write', ptyId: 41, data: 'x' }))]],
  // The app quits. Each agent ends its own way, and one that does not is killed after its last key.
  [{}, [...start, spawn(1, 's1', 41, { taskId: null, exitSequence: ['/exit\r', { delayMs: 100 }, '\u0003'] }), started(900), spawn(2, 's2', 42, { taskId: null, exitSequence: ['/quit\r'] }), started(901), spawn(3, 's3', 43, { taskId: null }), started(902), spawn(4, 's4', 44, { taskId: null, exitSequence: ['/exit\r'] }), started(903), spawn(5, 's5', 45, { taskId: null, exitSequence: ['/exit\r'] }), started(904), spawn(6, 's6', 46, { taskId: null }), exit('s5', 5),
    suspend(7, 9), suspend(8, 1, { sessionId: 's2', consoleCloseIsGraceful: false, exitSequence: ['bye\r', { delayMs: 40 }] }, { sessionId: 's4', consoleCloseIsGraceful: true, exitSequence: ['no\r'] }), advance(200), exit('s2', 2), advance(1700), started(905), look]],
  // The program is asked to end for a newer one.
  [{}, [...start, ask(1, 'retireIfIdle', { daemonPid: 4243 }), spawn(2, 's1', 41), ask(3, 'retireIfIdle', { daemonPid: 4242 }), started(900), ask(4, 'retireIfIdle', { daemonPid: 4242 }), exit('s1', 1), advance(300), ask(5, 'retireIfIdle', { daemonPid: 4242 }), spawn(6, 's1', 42), advance(300)]],
  // Terminal output and keys, a port that is gone, and messages that mean nothing.
  [{}, [...start, { do: 'post', message: { type: 'data', sessionId: 's1', data: 'caf\u00e9' } }, { do: 'say', app: 'a', message: { t: 'port', message: { type: 'write', sessionId: 's1' } }, text: 'typed \u00e9' }, { do: 'say', app: 'a', message: { t: 'port', message: { type: 'ack', sessionId: 's1', bytes: 5 } } },
    { do: 'say', app: 'a', message: { t: 'later' } }, { do: 'say', app: 'a', message: 'text' }, drop(), { do: 'post', message: { type: 'data', sessionId: 's1', data: 'lost' } }, connect(), { do: 'post', message: { type: 'data', sessionId: 's1', data: 'again' } }, ask(1, 'aMethodOfTheCore', { a: 1 }), { do: 'answer', method: 'aMethodOfTheCore', result: { z: 1, a: [null] } }, ask(2, 'toString'), { do: 'answer', method: 'toString', result: null }]],
  // Answers over one frame: in parts, past the limit of those, and for an app that joins none.
  [{}, [...start, ask(1, 'getRawScrollback'), { do: 'answerLong', method: 'getRawScrollback', letters: 1_300_000 }, ask(2, 'getRawScrollback'), { do: 'answerLong', method: 'getRawScrollback', letters: 400_000 }, ask(3, 'getDiagnostics'), { do: 'answerLong', method: 'getDiagnostics', letters: 600_000, inObject: true }, ask(4, 'getScrollbackForRenderer', { sessionId: 's1', rendererId: 1, requestId: 7 }), { do: 'replay', requestId: 7, letters: 1_200_000 }]],
  [{ maxSplitMessageBytes: 1_100_000 }, [...start, ask(1, 'getRawScrollback'), { do: 'answerLong', method: 'getRawScrollback', letters: 1_300_000 }, ask(2, 'getScrollbackForRenderer', { sessionId: 's1', rendererId: 1, requestId: 7 }), { do: 'replay', requestId: 7, letters: 1_300_000 }, ask(3, 'getScrollbackForRenderer', { sessionId: 's1', rendererId: 1, requestId: 7 }), { do: 'replay', requestId: 7, letters: 20 }]],
  [{}, [app('a', { joinsParts: undefined }), connect(), ask(1, 'getRawScrollback'), { do: 'answerLong', method: 'getRawScrollback', letters: 300_000 }, ask(2, 'getRawScrollback'), { do: 'answer', method: 'getRawScrollback', result: 'short' }]],
  // A drop in the middle, with a stream that lost its start.
  [{ keepsBytes: 1 }, [write('t.jsonl', 'one\n'), write('hooks/1.rec', 'a\nb\nc\n{}'), ...start, ask(1, 'watchFiles', { sessionId: 's1', files: [{ key: '0', path: at('t.jsonl') }] }), advance(600), ask(2, 'watchHooks', { sessionId: 's1', directory: at('hooks') }), advance(600), drop(), ...noise, write('t.jsonl', 'one\ntwo\n'), advance(20), connect(), advance(700), app('again', { bootId: 'boot-2' }), drop(), ...noise, connect('again'), advance(700)]],
  // Hooks and files of a session: watched, let go of, and the last of them told before the session's end.
  [{}, [write('hooks/1-a.rec', 'a\nb\nc\n{"n":1}'), write('status.json', '{"s":1}'), ...start, spawn(1, 's1', 41), started(900), ask(2, 'watchHooks', { sessionId: 's1', directory: at('hooks'), statusFile: at('status.json') }), advance(700), write('hooks/2-b.rec', 'a\nb\nc\n{"n":2}'), exit('s1', 1), advance(700), exit('s1', 1),
    ask(3, 'watchHooks', { sessionId: 's1', directory: at('hooks'), statusFile: '' }), advance(5), ask(4, 'unwatchHooks', { sessionId: 's1' }), advance(700), ask(5, 'unwatchHooks', { sessionId: 's2' }), advance(5), ask(6, 'watchHooks', { sessionId: 's1', directory: '/tmp/hooks' }), ask(7, 'watchHooks', { sessionId: 's1', directory: at('hooks'), statusFile: '/etc/passwd' })]],
  [{}, [write('t.jsonl', 'twelve bytes'), ...start, ask(1, 'watchFiles', { sessionId: 's1', files: [{ key: '0', path: at('t.jsonl') }, { key: '1', path: at('not-yet.jsonl') }] }), advance(700), { do: 'append', path: at('t.jsonl'), text: ' more' }, advance(700), ask(2, 'unwatchFiles', { sessionId: 's1' }), advance(700),
    ask(3, 'watchFiles', { sessionId: 's1', files: [{ key: '0', path: '/etc/hostname' }] }), ask(4, 'watchFiles', { sessionId: 's1', files: [], searches: [{ key: 'found', directory: '/etc', depth: 2, fileName: 'rollout.jsonl' }] }), ask(5, 'watchFiles', { sessionId: 's2', files: [], searches: [{ key: 'found', directory: HOME, depth: 2, fileName: 't.jsonl' }] }), advance(700)]],
  // Files written: new, over an old one, with modes, and through a link that stays one.
  [{}, [{ do: 'folder', path: HOME }, write('old.json', 'old and much longer'), write('mine.json', 'old', 0o600), write('dotfiles/settings.json', 'old', 0o640), { do: 'link', path: at('settings.json'), to: at('dotfiles/settings.json') }, { do: 'write', path: '/etc/shared.json', text: 'shared' }, { do: 'link', path: at('out.json'), to: '/etc/shared.json' }, ...start,
    ask(1, 'writeFiles', { files: [{ path: at('.kangentic/s1/bridge.sh'), content: '#!/bin/sh\n', mode: 0o755 }, { path: at('old.json'), content: 'new' }, { path: at('mine.json'), content: 'new', mode: 0o644, keepExistingMode: true }, { path: at('not-there.json'), content: 'new', mode: 0o644, keepExistingMode: true }, { path: at('settings.json'), content: 'new' }], directories: [at('made/deep')] }),
    ask(2, 'writeFileRaw', { path: at('raw.txt'), mode: 0o644 }, 'caf\u00e9'), ask(3, 'writeFileRaw', { path: at('empty.txt') }), ask(4, 'writeFiles', { files: [{ path: at('..cache/x'), content: 'kept' }] }), ask(5, 'writeFiles', { files: [{ path: at('out.json'), content: 'ours' }] }), ask(6, 'writeFiles', { files: [] })]],
  // Writes that are refused, or find something else than they expect.
  [{}, [write('changed.json', 'edited'), write('fine.json', 'v1'), write('there.json', 'someone made this'), write('folder/x', ''), { do: 'link', path: at('nowhere'), to: at('gone') }, ...start,
    ask(1, 'writeFiles', { files: [{ path: at('changed.json'), content: 'ours', expect: 'v1' }, { path: at('fine.json'), content: 'ours', expect: 'v1' }, { path: at('there.json'), content: 'ours', expect: null }, { path: at('new.json'), content: 'ours', expect: null }, { path: at('gone.json'), content: 'ours', expect: 'v1' }] }),
    ask(2, 'writeFiles', { files: [{ path: at('ok.json'), content: 'x' }, { path: '/etc/outside', content: 'x' }] }), ask(3, 'writeFiles', { files: [{ path: 'relative.txt', content: 'x' }] }), ask(4, 'writeFiles', { files: [{ path: at('../climb.txt'), content: 'x' }] }), ask(5, 'writeFiles', { files: [], directories: ['/tmp'] }), ask(6, 'writeFiles', { files: [{ path: at('nowhere'), content: 'x', expect: null }] }),
    { do: 'fail', call: 'link', path: at('no-links.json'), code: 'EPERM' }, { do: 'fail', call: 'link', path: at('refused.json'), code: 'EACCES' }, { do: 'fail', call: 'rename', path: at('stuck.json'), code: 'EACCES' }, ask(7, 'writeFiles', { files: [{ path: at('no-links.json'), content: 'x', expect: null }] }), ask(8, 'writeFiles', { files: [{ path: at('refused.json'), content: 'x', expect: null }] }), ask(9, 'writeFiles', { files: [{ path: at('first.json'), content: 'x' }, { path: at('stuck.json'), content: 'x' }, { path: at('last.json'), content: 'x' }] })]],
  // A folder below the home that belongs to somebody else.
  [{}, [write('theirs/notes.txt', 'theirs'), ...start, { do: 'fail', call: 'mkdir', path: at('theirs/made'), code: 'EACCES' }, { do: 'fail', call: 'unlink', path: at('theirs/notes.txt'), code: 'EACCES' },
    ask(1, 'writeFiles', { files: [{ path: at('theirs/made/x.json'), content: 'x' }] }), ask(2, 'writeFiles', { files: [], directories: [at('theirs/made')] }), ask(3, 'removeFiles', { paths: [at('theirs/notes.txt')] }), ask(4, 'readFile', { path: at('theirs/notes.txt') })]],
  // Files read, looked for and removed.
  [{}, [write('there.json', 'hello'), write('a.json', 'v1'), write('b.json', 'edited'), write('c.json', 'x'), write('folder/x', ''), { do: 'folder', path: at('a/b') }, ...start, ask(1, 'readFile', { path: at('there.json') }), ask(2, 'readFile', { path: at('there.json'), maxBytes: 3 }), ask(3, 'readFile', { path: at('there.json'), maxBytes: -1 }), ask(4, 'readFile', { path: at('gone') }), ask(5, 'readFile', { path: at('folder') }), ask(6, 'readFile', { path: '/etc/passwd' }),
    ask(7, 'pathPresence', { paths: [at('there.json'), at('gone'), at('folder')] }), ask(8, 'pathPresence', { paths: [at('there.json'), '/etc'] }), { do: 'fail', call: 'access', path: at('c.json'), code: 'EACCES' }, ask(9, 'pathPresence', { paths: [at('c.json')] }), ask(10, 'removeFiles', { paths: [at('c.json'), at('folder')] }), ask(11, 'removeFiles', { paths: [at('c.json'), '/etc/x'] }),
    ask(12, 'removeFiles', { paths: [at('a.json'), at('b.json'), at('c.json'), at('gone')], expect: { [at('a.json')]: 'v1', [at('b.json')]: 'v1', [at('gone')]: 'v1' } }), ask(13, 'removeFiles', { paths: [at('gone')] }), ask(14, 'removeEmptyDirectories', { paths: [at('a/b'), at('a'), at('folder'), at('gone')] }), ask(15, 'removeEmptyDirectories', { paths: [at('folder'), '/etc'] })]],
  // A file over the most that is read at once, with an end that counts from its own end.
  [{}, [{ do: 'fill', path: at('large'), bytes: 1_048_700 }, ...start, ask(1, 'readFile', { path: at('large'), maxBytes: -100 }), ask(2, 'readFile', { path: at('large') }), ask(3, 'readFile', { path: at('large'), maxBytes: 2_000_000 }), { do: 'fail', call: 'access', path: at('large'), code: 'EACCES' }, ask(4, 'pathPresence', { paths: [at('large'), '/etc'] })]],
  // The versions installed beside this one, a JSON file patched, the ports, and a command in a folder it may not use.
  [{ programDirectory: at(`${VERSIONS}/0.53.0`) }, [...versions, advance(5), ...start, ask(1, 'programInfo'), ask(2, 'pruneVersions', { keep: ['0.52.0'], olderThanDays: 2 }), ask(3, 'pruneVersions', { keep: [], olderThanDays: 1 }), ask(4, 'programInfo'), write('c.json', '{"a":{}}'), ask(5, 'jsonPatch', { path: at('c.json'), ops: [{ op: 'set', at: ['a', 'b'], value: 1 }], lockDirectory: '' }), advance(50), ask(6, 'jsonPatch', { path: '/etc/c.json', ops: [] }), ask(7, 'jsonPatch', { path: at('c.json'), ops: [], lockDirectory: '/tmp/lock' }),
    ask(8, 'runCommand', { file: 'true', args: [], cwd: '/tmp', timeoutMs: 1000 }), { do: 'write', path: '/proc/net/tcp', text: '  sl  local_address\n   0: 0100007F:1C84 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 11111 1\n' }, ask(9, 'listeningPorts')]],
  [{}, [...start, ask(1, 'programInfo'), ask(2, 'pruneVersions', { keep: [], olderThanDays: 0 }), ask(3, 'listeningPorts'), { do: 'dispose' }, look, advance(20)]],
];
